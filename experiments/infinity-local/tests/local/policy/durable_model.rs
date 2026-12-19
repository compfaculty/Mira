//! Durable accounting for the isolated Infinity mock, including restored rounds.

use super::*;
use infinity_provider_protocol::ToolDefinition;
use mira_execution::{
    Deduplication, EnqueueKey,
    surreal::agent::{AgentRun, ProviderCall, RunLimits, SurrealTurnStore, Usage as Charge},
};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

// A request fits in one context. The fixture budgets for the original
// prompt, the approved tool result and one subsequent user message.
pub const LIMITS: RunLimits = RunLimits {
    tokens: 3 * CONTEXT as u32,
    credits: 6 * CONTEXT as u32,
    calls: 3,
};

// Independently pinned from infinity-agent-core 0.2.0 src/default_prompt.md.
// A runtime upgrade requires review before changing this fixture profile.
const BASE_SHA256: [u8; 32] = [
    0x21, 0x16, 0xf0, 0x00, 0x15, 0xb0, 0x24, 0xc7, 0x08, 0x67, 0x5c, 0x86, 0xf7, 0x31, 0xfa, 0x38,
    0x7b, 0xa5, 0x84, 0x4d, 0x0b, 0x32, 0x49, 0x44, 0x51, 0x7e, 0x2e, 0x88, 0xb3, 0xac, 0x37, 0xa7,
];

enum Prompt {
    Absent,
    Root,
}

impl Prompt {
    fn accepts(&self, run: &AgentRun, preamble: Option<&str>) -> bool {
        match (self, preamble) {
            (Self::Absent, None) => true,
            (Self::Root, Some(text)) if text.len() <= CONTEXT => {
                let id = run.scope()[2];
                // The host authenticates the run. Require lowercase UUID syntax
                // before interpolating the ID into the pinned prompt format.
                if id.len() != 36
                    || !id.bytes().enumerate().all(|(i, b)| match i {
                        8 | 13 | 18 | 23 => b == b'-',
                        _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
                    })
                {
                    return false;
                }
                let suffix =
                    format!("\n\nYour current thread ID is `{id}`. The root thread ID is `{id}`.");
                text.strip_suffix(&suffix).is_some_and(|base| {
                    <[u8; 32]>::from(Sha256::digest(base.as_bytes())) == BASE_SHA256
                })
            }
            _ => false,
        }
    }
}

struct ExpectedInput {
    prompt: Prompt,
    history: Vec<Message>,
    tools: Vec<ToolDefinition>,
}

// One host-issued round per model call. Clones share both the immutable
// scope and the slot. Infinity retries cannot allocate new identities.
#[derive(Default, Clone)]
pub struct Admission {
    scope: Arc<OnceLock<AgentRun>>,
    next: Arc<Mutex<Option<(EnqueueKey, ExpectedInput)>>>,
}

impl Admission {
    pub fn bind(&self, run: &AgentRun) -> Result<(), CompletionError> {
        let [tenant, principal, id] = run.scope();
        self.scope
            .set(AgentRun::new(tenant, principal, id).map_err(|_| denied())?)
            .map_err(|_| denied())
    }

    fn allow_probe(&self, key: &str) -> Result<(), CompletionError> {
        self.allow(
            key,
            ExpectedInput {
                prompt: Prompt::Absent,
                history: request().chat_history,
                tools: vec![],
            },
        )
    }

    pub fn allow_thread(&self, key: &str, history: Vec<Message>) -> Result<(), CompletionError> {
        let tool: &dyn Tool<ChannelSender> = &Double::default();
        self.allow(
            key,
            ExpectedInput {
                prompt: Prompt::Root,
                history,
                tools: vec![ToolDefinition {
                    name: tool.name().into(),
                    description: tool.description().into(),
                    parameters: tool.parameters(),
                }],
            },
        )
    }

    fn allow(&self, key: &str, expected: ExpectedInput) -> Result<(), CompletionError> {
        if expected.history.is_empty() {
            return Err(denied());
        }
        encoded_size(&(&expected.history, &expected.tools))?;
        self.scope.get().ok_or_else(denied)?;
        let mut slot = self.next.lock().map_err(|_| denied())?;
        if slot.is_some() {
            return Err(denied());
        }
        *slot = Some((EnqueueKey::new(key).map_err(|_| denied())?, expected));
        Ok(())
    }

    fn take(
        &self,
        request: &CompletionRequest,
    ) -> Result<(&AgentRun, EnqueueKey), CompletionError> {
        let run = self.scope.get().ok_or_else(denied)?;
        let (key, expected) = self
            .next
            .lock()
            .map_err(|_| denied())?
            .take()
            .ok_or_else(denied)?;
        if !expected.prompt.accepts(run, request.preamble.as_deref())
            || request.chat_history != expected.history
            || request.tools != expected.tools
        {
            return Err(denied());
        }
        Ok((run, key))
    }
}

#[derive(Clone)]
pub struct DurableModel {
    pub model: MockCompletionModel,
    pub store: Arc<SurrealTurnStore>,
    pub admission: Admission,
}

// bounds limits the entire synthetic request to 8192 bytes.
fn terms(key: EnqueueKey, input: u64, cap: u64) -> ProviderCall {
    ProviderCall {
        key,
        profile: EnqueueKey::new("offline-v1").unwrap(),
        input_tokens: input as u32,
        output_cap: cap as u32,
        credit_cap: (input + 2 * cap) as u32,
    }
}

#[async_trait]
impl CompletionModel for DurableModel {
    async fn stream(&self, mut request: CompletionRequest) -> Result<ModelStream, CompletionError> {
        let (run, key) = self.admission.take(&request)?;
        let (input, cap) = bounds(&mut request)?;
        let call = terms(key, input, cap);
        let binding = serde_json::to_vec(&request).map_err(|_| denied())?;
        let reservation = self
            .store
            .reserve_request(run, LIMITS, &call, &binding)
            .await;
        if reservation != Ok(Deduplication::Inserted(())) {
            return Err(denied());
        }
        let (response, report) = verified(&self.model, request, input, cap).await?;
        let bytes = serde_json::to_vec(&(1u8, &response)).map_err(|_| denied())?;
        if bytes.len() > CONTEXT {
            return Err(denied());
        }
        self.store
            .settle_response(run, &call, &binding, charge(report), &bytes)
            .await
            .map_err(|_| denied())?;
        Ok(release(response))
    }
}

fn charge(report: Usage) -> Charge {
    Charge {
        input_tokens: report.input_tokens as u32,
        output_tokens: report.output_tokens as u32,
        credits: (report.input_tokens + 2 * report.output_tokens) as u32,
    }
}

// No provider handle or fallback. Recompute all terms from the host's
// reconstructed request and validate the saved chunks before releasing any.
#[derive(Clone)]
pub struct ReplayModel {
    pub store: Arc<SurrealTurnStore>,
    pub admission: Admission,
}

#[async_trait]
impl CompletionModel for ReplayModel {
    async fn stream(&self, mut request: CompletionRequest) -> Result<ModelStream, CompletionError> {
        let (run, key) = self.admission.take(&request)?;
        let (input, cap) = bounds(&mut request)?;
        let call = terms(key, input, cap);
        let binding = serde_json::to_vec(&request).map_err(|_| denied())?;
        let saved = self
            .store
            .recover_response(run, &call, &binding)
            .await
            .map_err(|_| denied())?;
        decode(&saved.bytes, saved.usage, input, cap)
    }
}

fn decode(
    bytes: &[u8],
    expected: Charge,
    input: u64,
    cap: u64,
) -> Result<ModelStream, CompletionError> {
    if bytes.len() > CONTEXT {
        return Err(denied());
    }
    let (version, chunks): (u8, Vec<StreamChunk>) =
        serde_json::from_slice(bytes).map_err(|_| denied())?;
    if version != 1 {
        return Err(denied());
    }
    let mut checked = CheckedChunks::default();
    let mut chunks = chunks.into_iter();
    while let Some(chunk) = chunks.next() {
        if let Some(report) = checked.push(chunk, input, cap)? {
            if chunks.len() != 0 || charge(report) != expected {
                return Err(denied());
            }
            return Ok(release(checked.chunks));
        }
    }
    Err(denied())
}

pub async fn cancel_provider(store: Arc<SurrealTurnStore>) -> AgentRun {
    let run = || AgentRun::new("fixture", "operator", "cancel-provider").unwrap();
    let (model, mut control) = mock_model();
    let admission = Admission::default();
    admission.bind(&run()).unwrap();
    admission.allow_probe("input-1").unwrap();
    let provider = DurableModel {
        model,
        store: store.clone(),
        admission: admission.clone(),
    };
    let active = provider.clone();
    let task = tokio::spawn(async move { active.stream(request()).await });
    let sent = timeout(Duration::from_secs(4), control.next_request())
        .await
        .expect("cancellation provider request");
    task.abort();
    assert!(matches!(task.await,Err(e) if e.is_cancelled()));
    admission.allow_probe("input-2").unwrap();
    assert!(provider.stream(request()).await.is_err());
    assert!(control.try_next_request().is_none());
    let held = store.remaining(&run()).await.unwrap().unwrap();
    assert_eq!(
        held.tokens,
        LIMITS.tokens - encoded_size(&sent).unwrap() as u32 - 4
    );
    assert!(held.pending.is_some());
    run()
}

pub fn report(request: &CompletionRequest) -> Usage {
    let call = infinity_provider_protocol::ToolCall::new(CALL, ACTION, json!({"value":21}));
    usage(request, encoded_size(&call).unwrap())
}

fn alter_thread_id(request: &mut CompletionRequest, marker: &str) {
    let text = request.preamble.as_mut().unwrap();
    let i = text.find(marker).unwrap() + marker.len();
    let replacement = if text.as_bytes()[i] == b'0' { "1" } else { "0" };
    text.replace_range(i..i + 1, replacement);
}

// Use a fresh scope so deduplication and exhausted budgets cannot mask a
// missed admission check. The original request already passed host validation.
async fn check_denials(store: Arc<SurrealTurnStore>, run: &AgentRun, original: &CompletionRequest) {
    // Keep the real root ID so a stale suffix cannot mask other mutations.
    let scope = AgentRun::new("admission-denials", "operator", run.scope()[2]).unwrap();
    let admission = Admission::default();
    admission.bind(&scope).unwrap();
    let (model, mut control) = mock_model();
    let provider = DurableModel {
        model,
        store: store.clone(),
        admission: admission.clone(),
    };
    assert!(store.remaining(&scope).await.unwrap().is_none());
    admission
        .allow_thread("control", original.chat_history.clone())
        .unwrap();
    assert!(admission.take(original).is_ok());

    // Change both IDs and the host binding together. Only the syntax check
    // should reject this otherwise matching root prompt.
    let id = run.scope()[2];
    let mut malformed = id.to_owned();
    malformed.replace_range(..1, "Z");
    let invalid = Admission::default();
    invalid
        .bind(&AgentRun::new("fixture", "operator", &malformed).unwrap())
        .unwrap();
    let mut matching = original.clone();
    matching.preamble = Some(original.preamble.as_ref().unwrap().replace(id, &malformed));
    invalid
        .allow_thread("invalid", original.chat_history.clone())
        .unwrap();
    assert!(invalid.take(&matching).is_err());

    for change in [
        |r: &mut CompletionRequest| r.preamble = None,
        |r: &mut CompletionRequest| r.preamble.as_mut().unwrap().replace_range(..1, "X"),
        |r: &mut CompletionRequest| r.preamble.as_mut().unwrap().push_str("\n\nextra"),
        |r: &mut CompletionRequest| {
            r.preamble
                .as_mut()
                .unwrap()
                .insert_str(0, &"x".repeat(CONTEXT))
        },
        |r: &mut CompletionRequest| alter_thread_id(r, "current thread ID is `"),
        |r: &mut CompletionRequest| alter_thread_id(r, "root thread ID is `"),
        |r: &mut CompletionRequest| r.chat_history[0] = Message::user("double 22"),
        |r: &mut CompletionRequest| r.chat_history.swap(0, 1),
        |r: &mut CompletionRequest| r.tools[0].name = "other".into(),
        |r: &mut CompletionRequest| r.tools[0].description.push_str("changed"),
        |r: &mut CompletionRequest| r.tools[0].parameters = json!({}),
        |r: &mut CompletionRequest| r.tools.clear(),
        |r: &mut CompletionRequest| r.tools.push(r.tools[0].clone()),
    ] {
        let mut changed = original.clone();
        change(&mut changed);
        // Check the slot directly so downstream context limits cannot mask a miss.
        admission
            .allow_thread("direct", original.chat_history.clone())
            .unwrap();
        assert!(admission.take(&changed).is_err());
        admission
            .allow_thread("round", original.chat_history.clone())
            .unwrap();
        assert!(provider.stream(changed).await.is_err());
        assert!(provider.clone().stream(original.clone()).await.is_err());
        assert!(control.try_next_request().is_none());
        assert!(store.remaining(&scope).await.unwrap().is_none());
    }
}

pub async fn check_recovery(
    store: Arc<SurrealTurnStore>,
    run: &AgentRun,
    requests: [CompletionRequest; 2],
) {
    check_denials(store.clone(), run, &requests[0]).await;
    let admission = Admission::default();
    admission.bind(run).unwrap();
    let (model, mut control) = mock_model();
    let replay = ReplayModel {
        store: store.clone(),
        admission: admission.clone(),
    };
    let provider = DurableModel {
        model,
        store,
        admission: admission.clone(),
    };
    for (key, mut request) in ["result-1", "input-2", "input-3"]
        .into_iter()
        .zip(requests.into_iter().chain([request()]))
    {
        let (input, cap) = bounds(&mut request).unwrap();
        let call = terms(EnqueueKey::new(key).unwrap(), input, cap);
        // The two recorded requests already passed host admission before dispatch.
        let allow = || {
            if key == "input-3" {
                admission.allow_probe(key)
            } else {
                admission.allow_thread(key, request.chat_history.clone())
            }
        };
        allow().unwrap();
        let recovered = replay.stream(request.clone()).await;
        if key == "input-3" {
            assert!(recovered.is_err());
        } else {
            let mut chunks = recovered.unwrap();
            let expected_text = if key == "result-1" { "42" } else { "confirmed" };
            assert!(
                matches!(chunks.next().await,Some(Ok(StreamChunk::Text(text))) if text == expected_text)
            );
            assert!(matches!(
                chunks.next().await,
                Some(Ok(StreamChunk::Final(_)))
            ));
            assert!(chunks.next().await.is_none());

            // Same serialized size and final message, different earlier history.
            let mut changed = request.clone();
            assert_eq!(changed.chat_history[0], Message::user("double 21"));
            changed.chat_history[0] = Message::user("double 22");
            assert_eq!(encoded_size(&changed).unwrap(), input);
            // Exercise the durable binding independently of the new history guard.
            admission
                .allow_thread(key, changed.chat_history.clone())
                .unwrap();
            assert!(replay.stream(changed).await.is_err());
        }
        let expected = if key == "input-3" {
            Err(mira_execution::JobError::LimitExceeded)
        } else {
            Ok(Deduplication::Existing(()))
        };
        assert_eq!(
            provider
                .store
                .reserve_request(run, LIMITS, &call, &serde_json::to_vec(&request).unwrap())
                .await,
            expected
        );
        allow().unwrap();
        assert!(provider.stream(request).await.is_err());
        assert!(control.try_next_request().is_none());
    }
}

#[test]
fn admission_is_bound_once_and_cannot_be_reused_or_overwritten() {
    let admission = Admission::default();
    let run = AgentRun::new("tenant", "operator", "run").unwrap();
    assert!(admission.allow_probe("first").is_err());
    admission.bind(&run).unwrap();
    assert!(
        admission
            .bind(&AgentRun::new("other", "operator", "run").unwrap())
            .is_err()
    );
    assert!(admission.take(&request()).is_err());
    admission.allow_probe("first").unwrap();
    assert!(admission.allow_probe("second").is_err());
    let clone = admission.clone();
    let (scope, key) = clone.take(&request()).unwrap();
    assert!(scope == &run);
    assert_eq!(key.as_str(), "first");
    assert!(admission.take(&request()).is_err());
    admission.allow_probe("second").unwrap();
    let mut changed = request();
    changed.chat_history[0] = Message::user("changed");
    assert!(clone.take(&changed).is_err());
    assert!(admission.take(&request()).is_err());
}

#[test]
fn recovery_validates_complete_response_before_releasing_chunks() {
    let report = usage(&request(), 2);
    let charge = charge(report);
    let input = report.input_tokens;
    let text = StreamChunk::Text("ok".into());
    let end = StreamChunk::Final(infinity_provider_protocol::FinalResponse {
        usage: Some(report),
    });
    let encode =
        |version: u8, chunks: &[StreamChunk]| serde_json::to_vec(&(version, chunks)).unwrap();
    let valid = encode(1, &[text.clone(), end.clone()]);
    assert!(decode(&valid, charge, input, 2).is_ok());
    assert!(
        decode(
            &valid,
            Charge {
                credits: 1,
                ..charge
            },
            input,
            2
        )
        .is_err()
    );
    assert!(decode(&valid, charge, input, 1).is_err());
    for invalid in [
        vec![0; CONTEXT + 1],
        b"{".to_vec(),
        encode(2, &[text.clone(), end.clone()]),
        encode(1, std::slice::from_ref(&text)),
        encode(1, &[StreamChunk::Text("x".into()), end.clone()]),
        encode(1, &[text.clone(), end.clone(), text]),
    ] {
        assert!(decode(&invalid, charge, input, 2).is_err());
    }
}

pub(crate) mod reconciliation;

#[test]
fn admission_rejects_injected_history_before_reservation() {
    let admission = Admission::default();
    admission
        .bind(&AgentRun::new("tenant", "operator", "run").unwrap())
        .unwrap();
    assert!(admission.allow_thread("empty", vec![]).is_err());
    assert!(
        admission
            .allow_thread("oversized", vec![Message::user("x".repeat(CONTEXT))])
            .is_err()
    );
    admission.allow_probe("round").unwrap();
    let mut changed = request();
    changed.chat_history.insert(0, Message::user("unexpected"));
    assert!(admission.take(&changed).is_err());
    assert!(admission.take(&request()).is_err());
}

#[test]
fn first_thread_request_rejects_an_untrusted_preamble() {
    let admission = Admission::default();
    let id = "a3a97722-2bba-4a1a-b24c-46e07b635b75";
    admission
        .bind(&AgentRun::new("fixture", "operator", id).unwrap())
        .unwrap();
    let tool: &dyn Tool<ChannelSender> = &Double::default();
    let mut input = request();
    input.tools.push(ToolDefinition {
        name: tool.name().into(),
        description: tool.description().into(),
        parameters: tool.parameters(),
    });
    for preamble in [None, Some(String::new()), Some("untrusted".into())] {
        input.preamble = preamble;
        admission
            .allow_thread("first", input.chat_history.clone())
            .unwrap();
        assert!(admission.take(&input).is_err());
    }
    let mut probe = request();
    probe.preamble = Some(String::new());
    admission.allow_probe("probe").unwrap();
    assert!(admission.take(&probe).is_err());
    assert!(admission.clone().take(&request()).is_err());
}
