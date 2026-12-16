//! Per-run accounting for the deterministic mock only. Synthetic prices and token counts.
use super::*;
use futures_util::{StreamExt, stream};
use infinity_provider_protocol::{
    CompletionError, CompletionModel, CompletionRequest, ErrorClass, ModelStream, StreamChunk,
    Usage, mock::MockCompletionModel,
};

#[path = "policy/approval.rs"]
mod approval;

const OUTPUT_CAP: u64 = 128;
const CONTEXT: usize = 8192;
const RUN_LIMIT: Balance = Balance {
    tokens: 65536,
    credits: 65536,
};
const MAX_ROUNDS: usize = 8;
const MAX_CHUNKS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Balance {
    tokens: u64,
    credits: u64,
}

impl Balance {
    // Synthetic pricing: one credit per input token and two per output token.
    fn price(input: u64, output: u64) -> Option<Self> {
        Some(Self {
            tokens: input.checked_add(output)?,
            credits: input.checked_add(output.checked_mul(2)?)?,
        })
    }
}

struct Round {
    input: u64,
    cap: u64,
    settled: Option<Usage>,
}

// A single sequential run. An unresolved request retains its full reservation
// and blocks follow-up requests, including Infinity's internal retries.
struct Budget {
    left: Balance,
    rounds: Vec<Round>,
}

impl Budget {
    fn reserve(&mut self, input: u64, cap: u64) -> Option<usize> {
        if input == 0
            || cap == 0
            || cap > OUTPUT_CAP
            || self.rounds.len() >= MAX_ROUNDS
            || self.rounds.last().is_some_and(|r| r.settled.is_none())
        {
            return None;
        }
        let cost = Balance::price(input, cap)?;
        self.left = Balance {
            tokens: self.left.tokens.checked_sub(cost.tokens)?,
            credits: self.left.credits.checked_sub(cost.credits)?,
        };
        let id = self.rounds.len();
        self.rounds.push(Round {
            input,
            cap,
            settled: None,
        });
        Some(id)
    }

    fn settle(&mut self, id: usize, usage: Usage) -> Result<(), Denied> {
        let round = self.rounds.get_mut(id).ok_or(Denied)?;
        if let Some(previous) = round.settled {
            return if usage == previous {
                Ok(())
            } else {
                Err(Denied)
            };
        }
        if usage.input_tokens != round.input
            || usage.output_tokens == 0
            || usage.output_tokens > round.cap
            || usage.cached_input_tokens != 0
            || usage.input_tokens.checked_add(usage.output_tokens) != Some(usage.total_tokens)
        {
            return Err(Denied);
        }
        let refund = Balance::price(0, round.cap - usage.output_tokens).ok_or(Denied)?;
        self.left = Balance {
            tokens: self.left.tokens.checked_add(refund.tokens).ok_or(Denied)?,
            credits: self
                .left
                .credits
                .checked_add(refund.credits)
                .ok_or(Denied)?,
        };
        round.settled = Some(usage);
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
struct Denied;

fn denied() -> CompletionError {
    CompletionError::provider(ErrorClass::Fatal, "mock budget or usage denied")
}

#[derive(Clone)]
struct Metered {
    model: MockCompletionModel,
    budget: Arc<Mutex<Budget>>,
}

fn metered(left: Balance) -> (Metered, MockModelController) {
    let (model, control) = mock_model();
    let budget = Arc::new(Mutex::new(Budget {
        left,
        rounds: Vec::new(),
    }));
    (Metered { model, budget }, control)
}

// For this text-only fixture a request token is one serialized byte. Do not
// use this convention to estimate tokens or prices for a real provider.
fn encoded_size(value: &impl Serialize) -> Result<u64, CompletionError> {
    let mut bytes = [0u8; CONTEXT];
    let mut cursor = std::io::Cursor::new(bytes.as_mut_slice());
    serde_json::to_writer(&mut cursor, value).map_err(|_| denied())?;
    Ok(cursor.position())
}

#[async_trait]
impl CompletionModel for Metered {
    async fn stream(&self, mut request: CompletionRequest) -> Result<ModelStream, CompletionError> {
        let (input, cap) = bounds(&mut request)?;
        let id = self
            .budget
            .lock()
            .unwrap()
            .reserve(input, cap)
            .ok_or_else(denied)?;
        let (response, usage) = verified(&self.model, request, input, cap).await?;
        self.budget
            .lock()
            .unwrap()
            .settle(id, usage)
            .map_err(|_| denied())?;
        Ok(response)
    }
}

fn bounds(request: &mut CompletionRequest) -> Result<(u64, u64), CompletionError> {
    if request.additional_params.is_some() {
        return Err(denied());
    }
    let cap = request.max_tokens.unwrap_or(OUTPUT_CAP).min(OUTPUT_CAP);
    request.max_tokens = Some(cap);
    let input = encoded_size(request)?;
    if cap == 0 || input + cap > CONTEXT as u64 {
        return Err(denied());
    }
    Ok((input, cap))
}

async fn verified(
    model: &MockCompletionModel,
    request: CompletionRequest,
    input: u64,
    cap: u64,
) -> Result<(ModelStream, Usage), CompletionError> {
    // Infinity may dispatch a tool as soon as the ToolCall chunk arrives.
    // Release this small response only after validating its final usage.
    timeout(Duration::from_secs(2), async {
        let mut incoming = model.stream(request).await?;
        let mut chunks = Vec::new();
        let mut output = 0u64;
        while let Some(chunk) = incoming.next().await {
            let chunk = chunk?;
            let size = match &chunk {
                StreamChunk::Final(response) => {
                    let usage = response.usage.ok_or_else(denied)?;
                    if usage.output_tokens != output
                        || output == 0
                        || usage.input_tokens != input
                        || usage.cached_input_tokens != 0
                        || input.checked_add(output) != Some(usage.total_tokens)
                    {
                        return Err(denied());
                    }
                    chunks.push(Ok(chunk));
                    return Ok((Box::pin(stream::iter(chunks)) as ModelStream, usage));
                }
                StreamChunk::Text(text) => text.len() as u64,
                StreamChunk::ToolCall(call) => encoded_size(call)?,
                _ => return Err(denied()),
            };
            output = output.checked_add(size).ok_or_else(denied)?;
            if output > cap || chunks.len() >= MAX_CHUNKS {
                return Err(denied());
            }
            chunks.push(Ok(chunk));
        }
        Err(denied())
    })
    .await
    .map_err(|_| denied())?
}

fn usage(request: &CompletionRequest, output: u64) -> Usage {
    let input = encoded_size(request).unwrap();
    Usage {
        input_tokens: input,
        output_tokens: output,
        total_tokens: input + output,
        cached_input_tokens: 0,
    }
}

fn request() -> CompletionRequest {
    CompletionRequest {
        chat_history: vec![Message::user("test")],
        max_tokens: Some(4),
        ..Default::default()
    }
}

#[test]
fn insufficient_tokens_or_credits_never_reach_the_provider() {
    run(async {
        let exact = Balance::price(encoded_size(&request()).unwrap(), 4).unwrap();
        for left in [
            Balance {
                tokens: exact.tokens - 1,
                ..exact
            },
            Balance {
                credits: exact.credits - 1,
                ..exact
            },
        ] {
            let (model, mut control) = metered(left);
            assert!(model.stream(request()).await.is_err());
            assert!(control.try_next_request().is_none());
            let budget = model.budget.lock().unwrap();
            assert_eq!(budget.left, left);
            assert!(budget.rounds.is_empty());
        }
    });
}

#[test]
fn reserved_before_dispatch_and_settled_once() {
    run(async {
        let exact = Balance::price(encoded_size(&request()).unwrap(), 4).unwrap();
        let (model, mut control) = metered(exact);
        let (result, report) = tokio::join!(model.stream(request()), async {
            let seen = control.next_request().await;
            assert_eq!(seen.max_tokens, Some(4));
            assert_eq!(
                model.budget.lock().unwrap().left,
                Balance {
                    tokens: 0,
                    credits: 0
                }
            );
            let report = usage(&seen, 2);
            control.send_text("ok");
            control.finish_with_usage(Some(report));
            report
        });
        assert_eq!(result.unwrap().count().await, 2);
        {
            let mut budget = model.budget.lock().unwrap();
            let left = Balance {
                tokens: 2,
                credits: 4,
            };
            assert_eq!(budget.left, left);
            assert_eq!(budget.settle(0, report), Ok(()));
            assert_eq!(budget.settle(0, usage(&request(), 3)), Err(Denied));
            assert_eq!(budget.settle(1, report), Err(Denied));
            assert_eq!(budget.left, left);
        }
        assert!(model.stream(request()).await.is_err());
        assert!(control.try_next_request().is_none());
    });
}

fn assert_held(model: &Metered, sent: &CompletionRequest) {
    let input = encoded_size(sent).unwrap();
    let cap = sent.max_tokens.unwrap();
    let budget = model.budget.lock().unwrap();
    assert_eq!(budget.rounds.len(), 1);
    assert!(budget.rounds[0].settled.is_none());
    assert_eq!(budget.left.tokens, RUN_LIMIT.tokens - input - cap);
    assert_eq!(budget.left.credits, RUN_LIMIT.credits - input - 2 * cap);
}

#[test]
fn ambiguous_or_invalid_usage_blocks_further_dispatch() {
    run(async {
        let valid = usage(&request(), 2);
        for (text, report) in [
            ("ok", None),
            ("ok", Some(Usage::default())),
            (
                "ok",
                Some(Usage {
                    total_tokens: u64::MAX,
                    ..valid
                }),
            ),
            (
                "ok",
                Some(Usage {
                    cached_input_tokens: 1,
                    ..valid
                }),
            ),
            ("ok", Some(usage(&request(), 1))),
            ("12345", Some(usage(&request(), 5))),
        ] {
            let (model, mut control) = metered(RUN_LIMIT);
            let (result, sent) = tokio::join!(model.stream(request()), async {
                let sent = control.next_request().await;
                control.send_text(text);
                control.finish_with_usage(report);
                sent
            });
            assert!(result.is_err());
            assert_held(&model, &sent);
            assert!(model.stream(request()).await.is_err());
            assert!(control.try_next_request().is_none());
            assert_held(&model, &sent);
        }
    });
}

#[test]
fn incomplete_response_does_not_refund_or_forward_a_tool() {
    run(async {
        for missing_final in [true, false] {
            let (model, mut control) = metered(RUN_LIMIT);
            let (result, sent) = tokio::join!(model.stream(CompletionRequest::default()), async {
                let sent = control.next_request().await;
                assert_eq!(sent.max_tokens, Some(OUTPUT_CAP));
                control.send_tool_call(CALL, ACTION, json!({"value":21}));
                if missing_final {
                    control.drop_stream();
                } else {
                    control.finish();
                }
                sent
            });
            assert!(result.is_err());
            assert!(model.stream(request()).await.is_err());
            assert!(control.try_next_request().is_none());
            assert_held(&model, &sent);
        }
    });
}

#[test]
fn cancelled_request_and_concurrent_retry_share_one_hold() {
    run(async {
        let (model, mut control) = metered(RUN_LIMIT);
        let active = model.clone();
        let task = tokio::spawn(async move { active.stream(request()).await });
        let sent = control.next_request().await;
        assert!(model.stream(request()).await.is_err());
        task.abort();
        assert!(matches!(task.await, Err(e) if e.is_cancelled()));
        assert!(model.stream(request()).await.is_err());
        assert!(control.try_next_request().is_none());
        assert_held(&model, &sent);
    });
}

#[test]
fn oversized_inputs_and_iteration_exhaustion_never_reach_provider() {
    run(async {
        let (model, mut control) = metered(RUN_LIMIT);
        let mut oversized = request();
        oversized.preamble = Some("x".repeat(CONTEXT));
        assert!(model.stream(oversized).await.is_err());
        assert!(control.try_next_request().is_none());
        for _ in 0..MAX_ROUNDS {
            let (stream, ()) = tokio::join!(model.stream(request()), async {
                let sent = control.next_request().await;
                control.send_text("ok");
                control.finish_with_usage(Some(usage(&sent, 2)));
            });
            assert!(stream.is_ok());
        }
        let left = model.budget.lock().unwrap().left;
        assert!(model.stream(request()).await.is_err());
        assert!(control.try_next_request().is_none());
        assert_eq!(model.budget.lock().unwrap().left, left);
    });
}

#[cfg(feature = "durable")]
pub(super) mod durable_model {
    use super::*;
    use mira_execution::{
        Deduplication, EnqueueKey,
        surreal::agent::{AgentRun, ProviderCall, RunLimits, SurrealTurnStore, Usage as Charge},
    };
    use std::sync::OnceLock;

    // The host binds the launched thread before it delivers the only input.
    #[derive(Clone)]
    pub struct DurableModel {
        pub model: MockCompletionModel,
        pub store: Arc<SurrealTurnStore>,
        pub scope: Arc<OnceLock<AgentRun>>,
    }

    #[async_trait]
    impl CompletionModel for DurableModel {
        async fn stream(
            &self,
            mut request: CompletionRequest,
        ) -> Result<ModelStream, CompletionError> {
            let run = self.scope.get().ok_or_else(denied)?;
            let (input, cap) = bounds(&mut request)?;
            // bounds limits the entire synthetic request to 8192 bytes.
            let call = ProviderCall {
                key: EnqueueKey::new("input-1.round-1").map_err(|_| denied())?,
                profile: EnqueueKey::new("offline-v1").map_err(|_| denied())?,
                input_tokens: input as u32,
                output_cap: cap as u32,
                credit_cap: (input + 2 * cap) as u32,
            };
            let limits = RunLimits {
                tokens: CONTEXT as u32,
                credits: 2 * CONTEXT as u32,
                calls: 1,
            };
            if self.store.reserve_call(run, limits, &call).await != Ok(Deduplication::Inserted(()))
            {
                return Err(denied());
            }
            let (response, report) = verified(&self.model, request, input, cap).await?;
            let charge = Charge {
                input_tokens: call.input_tokens,
                output_tokens: report.output_tokens as u32,
                credits: (input + 2 * report.output_tokens) as u32,
            };
            self.store
                .settle_call(run, &call.key, charge)
                .await
                .map_err(|_| denied())?;
            Ok(response)
        }
    }

    pub async fn cancel_provider(store: Arc<SurrealTurnStore>) -> AgentRun {
        let run = || AgentRun::new("fixture", "operator", "cancel-provider").unwrap();
        let (model, mut control) = mock_model();
        let provider = DurableModel {
            model,
            store: store.clone(),
            scope: Arc::new(OnceLock::from(run())),
        };
        let active = provider.clone();
        let task = tokio::spawn(async move { active.stream(request()).await });
        let sent = control.next_request().await;
        task.abort();
        assert!(matches!(task.await,Err(e) if e.is_cancelled()));
        assert!(provider.stream(request()).await.is_err());
        assert!(control.try_next_request().is_none());
        let held = store.remaining(&run()).await.unwrap().unwrap();
        assert_eq!(
            held.tokens,
            CONTEXT as u32 - encoded_size(&sent).unwrap() as u32 - 4
        );
        assert!(held.pending.is_some());
        run()
    }

    pub fn report(request: &CompletionRequest) -> Usage {
        let call = infinity_provider_protocol::ToolCall::new(CALL, ACTION, json!({"value":21}));
        usage(request, encoded_size(&call).unwrap())
    }
}
