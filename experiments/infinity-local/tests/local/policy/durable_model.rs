//! Durable accounting for the isolated Infinity mock, including restored rounds.

use super::*;
use mira_execution::{
    Deduplication, EnqueueKey,
    surreal::agent::{AgentRun, ProviderCall, RunLimits, SurrealTurnStore, Usage as Charge},
};
use std::sync::OnceLock;

// A request fits in one context. The fixture budgets for the original
// prompt, the approved tool result and one subsequent user message.
pub const LIMITS: RunLimits = RunLimits {
    tokens: 3 * CONTEXT as u32,
    credits: 6 * CONTEXT as u32,
    calls: 3,
};

// One host-issued round per model call. Clones share both the immutable
// scope and the slot. Infinity retries cannot allocate new identities.
#[derive(Default, Clone)]
pub struct Admission {
    scope: Arc<OnceLock<AgentRun>>,
    next: Arc<Mutex<Option<(EnqueueKey, Message)>>>,
}

impl Admission {
    pub fn bind(&self, run: &AgentRun) -> Result<(), CompletionError> {
        let [tenant, principal, id] = run.scope();
        self.scope
            .set(AgentRun::new(tenant, principal, id).map_err(|_| denied())?)
            .map_err(|_| denied())
    }

    pub fn allow(&self, key: &str, expected: Message) -> Result<(), CompletionError> {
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
        if request.chat_history.last() != Some(&expected) {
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
        let reservation = self.store.reserve_call(run, LIMITS, &call).await;
        if reservation != Ok(Deduplication::Inserted(())) {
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
    let admission = Admission::default();
    admission.bind(&run()).unwrap();
    admission.allow("input-1", Message::user("test")).unwrap();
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
    admission.allow("input-2", Message::user("test")).unwrap();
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

pub async fn reject_replays(
    store: Arc<SurrealTurnStore>,
    run: &AgentRun,
    requests: [CompletionRequest; 2],
) {
    let admission = Admission::default();
    admission.bind(run).unwrap();
    let (model, mut control) = mock_model();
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
        let expected = if key == "input-3" {
            Err(mira_execution::JobError::LimitExceeded)
        } else {
            Ok(Deduplication::Existing(()))
        };
        assert_eq!(
            provider.store.reserve_call(run, LIMITS, &call).await,
            expected
        );
        admission
            .allow(key, request.chat_history.last().unwrap().clone())
            .unwrap();
        assert!(provider.stream(request).await.is_err());
        assert!(control.try_next_request().is_none());
    }
}

#[test]
fn admission_is_bound_once_and_cannot_be_reused_or_overwritten() {
    let admission = Admission::default();
    let run = AgentRun::new("tenant", "operator", "run").unwrap();
    assert!(admission.allow("first", Message::user("test")).is_err());
    admission.bind(&run).unwrap();
    assert!(
        admission
            .bind(&AgentRun::new("other", "operator", "run").unwrap())
            .is_err()
    );
    assert!(admission.take(&request()).is_err());
    admission.allow("first", Message::user("test")).unwrap();
    assert!(admission.allow("second", Message::user("test")).is_err());
    let clone = admission.clone();
    let (scope, key) = clone.take(&request()).unwrap();
    assert!(scope == &run);
    assert_eq!(key.as_str(), "first");
    assert!(admission.take(&request()).is_err());
    admission.allow("second", Message::user("changed")).unwrap();
    assert!(clone.take(&request()).is_err());
    assert!(admission.take(&request()).is_err());
}
