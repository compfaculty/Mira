//! One root thread, three provider rounds and one asynchronous tool call. No production provider.
use super::policy::durable_model::{
    Admission, DOUBLE_V1, DurableModel, LIMITS, ReplayModel, reconciliation, report,
};
use super::server::{Server, TIMEOUT};
use super::*;
use infinity_provider_protocol::{
    CompletionError, CompletionModel, CompletionRequest, ModelStream,
};
use mira_execution::surreal::agent::{
    AGENT_POLICY_SCHEMA_V1, AGENT_RESPONSE_SCHEMA_V1, Approval,
    runtime::{ApprovedTool, ToolAdapter, ToolOutcome},
};
use mira_execution::{
    Deduplication, EnqueueKey, JobError, JobKey, JobName,
    surreal::agent::{AGENT_SCHEMA_V1, ActionState, AgentRun, AgentTurn, SurrealTurnStore},
};
use std::{path::Path, time::SystemTime};
use surrealdb::types::{Array, RecordId};
use tokio::sync::{Notify, oneshot};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, TryAcquireError, mpsc};

const INPUT: &str = "input-1";
const TEXT: &str = "double 21";
const TENANT: &str = "fixture";
const PRINCIPAL: &str = "operator";

// Persist conversation data only. Never deserialize authority from model history.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    tenant: String,
    principal: String,
    info: ThreadInfo,
    messages: Vec<(InfinityMessage, String)>,
    state: ThreadState,
}

fn tool_key() -> JobKey {
    JobKey::new(JobName::new(ACTION).unwrap(), 1).unwrap()
}

fn validate(run: &AgentRun, turn: &AgentTurn) -> Result<Snapshot, JobError> {
    let invalid = JobError::InvalidState;
    if turn.history.len() > 65536 {
        return Err(JobError::PayloadTooLarge);
    }
    let snapshot: Snapshot = serde_json::from_slice(&turn.history).map_err(|_| invalid)?;
    let info = &snapshot.info;
    let state = &snapshot.state;
    let [
        (InfinityMessage::User { content }, input),
        (
            InfinityMessage::ToolCall {
                call,
                display_as: None,
            },
            _,
        ),
    ] = snapshot.messages.as_slice()
    else {
        return Err(invalid);
    };
    if snapshot.version != 1
        || run.scope()
            != [
                snapshot.tenant.as_str(),
                snapshot.principal.as_str(),
                info.root_thread_id.as_ref(),
            ]
        || info.parent_thread_id.is_some()
        || info.spawn_message_order.is_some()
        || info.spawn_tool_call_id.is_some()
        || info.closed
        || info.is_subscription_event
        || info.is_compaction
        || info.fresh_context
        || state.metadata.is_some()
        || !state.subscriptions.is_empty()
        || !state.pending_user_choices.is_empty()
        || state.processed_message_ids.len() != 1
        || !state.processed_message_ids.contains(input)
        || input != turn.input_key.as_str()
        || turn.revision != 1
        || *content != UserContent::text(std::str::from_utf8(&turn.payload).map_err(|_| invalid)?)
        || turn.tool != tool_key()
        || call.function.name != ACTION
        || call.id != CALL
        || call.call_id.is_some()
        || turn.arguments.len() != 1
        || call.function.arguments != json!({"value": turn.arguments[0]})
    {
        return Err(invalid);
    }
    Ok(snapshot)
}

struct Pending {
    inputs: RootInputs,
    run: AgentRun,
    _permit: OwnedSemaphorePermit,
}

async fn prepare(
    slots: &Arc<Semaphore>,
    store: Option<Arc<SurrealTurnStore>>,
    resume: Option<&AgentRun>,
) -> Result<(Pending, AgentTurn), TryAcquireError> {
    let permit = slots.clone().try_acquire_owned()?;
    let admission = Admission::default();
    let (model, control) = if let Some(scope) = resume {
        assert_eq!(&scope.scope()[..2], &[TENANT, PRINCIPAL]);
        let storage = store.as_ref().unwrap();
        assert!(storage.latest(scope).await.unwrap().is_none());
        (
            static_model(ReplayModel {
                store: storage.clone(),
                admission: admission.clone(),
            }),
            None,
        )
    } else if let Some(storage) = &store {
        let (model, control) = mock_model();
        (
            static_model(DurableModel {
                model,
                store: storage.clone(),
                admission: admission.clone(),
            }),
            Some(control),
        )
    } else {
        let (model, control) = model();
        (model, Some(control))
    };
    let history = InMemoryConversationStore::new();
    let state = InMemoryStateStore::new();
    let (tx, mut rx) = mpsc::channel(1);
    let tool = Double {
        pending: Some(tx),
        ..Default::default()
    };
    let id: ThreadId = match resume {
        Some(scope) => scope.scope()[2].into(),
        None => uuid::Uuid::new_v4().to_string().into(),
    };
    let run = AgentRun::new(TENANT, PRINCIPAL, id.as_ref()).unwrap();
    tool.grant.lock().unwrap().thread = Some(id.clone());
    let mut inputs = RootInputs::new(
        id.clone(),
        history.clone(),
        state.clone(),
        model,
        Some(tool.clone()),
    );
    inputs
        .submit(
            (InputMessage::user_text(id.clone(), TEXT), INPUT),
            None,
            || {
                if store.is_some() {
                    admission.bind(&run).unwrap();
                    admission
                        .allow_thread("input-1.round-1", vec![Message::user(TEXT)])
                        .unwrap();
                }
            },
        )
        .await
        .unwrap();
    let request = if let Some(mut control) = control {
        let request = timeout(TIMEOUT, control.next_request())
            .await
            .expect("initial provider request");
        assert_eq!(request.tools.len(), 1);
        assert_eq!(request.tools[0].name, ACTION);
        control.send_tool_call(CALL, ACTION, json!({"value":21}));
        if let Some(store) = &store {
            assert!(
                request.preamble.as_deref() == Some(DOUBLE_V1),
                "unexpected provider prompt"
            );
            let held = store.remaining(&run).await.unwrap().unwrap();
            assert!(held.pending.is_some());
            assert_eq!(held.calls, 2);
            control.finish_with_usage(Some(report(&request)));
        } else {
            control.finish();
        }
        assert!(control.try_next_request().is_none());
        Some(request)
    } else {
        None
    };
    inputs.finish().await.unwrap();
    let (call, argument) = timeout(TIMEOUT, rx.recv())
        .await
        .expect("settled tool call must be recovered")
        .unwrap();
    if let (Some(store), Some(request)) = (&store, request) {
        let left = store.remaining(&run).await.unwrap().unwrap();
        let usage = report(&request);
        assert!(left.pending.is_none());
        assert_eq!(left.tokens, LIMITS.tokens - usage.total_tokens as u32);
        assert_eq!(
            left.credits,
            LIMITS.credits - (usage.input_tokens + 2 * usage.output_tokens) as u32
        );
    }
    assert_eq!(call.to_string(), CALL);
    assert!(tool.grant.lock().unwrap().receipt.is_none());
    let snapshot = Snapshot {
        version: 1,
        tenant: TENANT.into(),
        principal: PRINCIPAL.into(),
        info: history.thread_info(&id).unwrap(),
        messages: history.thread_messages(&id).unwrap(),
        state: state.thread_state(&id),
    };
    let turn = AgentTurn {
        input_key: EnqueueKey::new(INPUT).unwrap(),
        revision: 1,
        payload: TEXT.as_bytes().to_vec(),
        history: serde_json::to_vec(&snapshot).unwrap(),
        tool: tool_key(),
        arguments: vec![argument],
    };
    Ok((
        Pending {
            inputs,
            run,
            _permit: permit,
        },
        turn,
    ))
}

async fn start(
    slots: &Arc<Semaphore>,
    store: &Arc<SurrealTurnStore>,
) -> Result<(Pending, AgentTurn), TryAcquireError> {
    let (pending, turn) = prepare(slots, Some(store.clone()), None).await?;
    validate(&pending.run, &turn).unwrap();
    assert_eq!(
        store.reserve_for_approval(&pending.run, &turn).await,
        Ok(Deduplication::Inserted(()))
    );
    Ok((pending, turn))
}

impl Pending {
    async fn stop(mut self) -> AgentRun {
        assert!(!self.inputs.is_closed());
        self.inputs.shutdown().await;
        assert!(self.inputs.is_closed());
        self.run
    }
}

async fn connect(server: &Server) -> SurrealTurnStore {
    SurrealTurnStore::new(&server.runtime().await, TIMEOUT).unwrap()
}

async fn restart(server: &mut Server) -> SurrealTurnStore {
    server.crash();
    server.start(false).await;
    connect(server).await
}

// A synthetic destination with its own commit and a unique per-action key.
fn destination(run: &AgentRun) -> RecordId {
    let mut key = run.scope().to_vec();
    key.push(INPUT);
    RecordId::new("fixture_effect", Array::from(key))
}

async fn lookup(server: &Server, run: &AgentRun) -> Option<u16> {
    server
        .runtime()
        .await
        .query("SELECT VALUE output FROM ONLY $effect")
        .bind(("effect", destination(run)))
        .await
        .unwrap()
        .check()
        .unwrap()
        .take(0)
        .unwrap()
}

fn approved_snapshot(run: &AgentRun, turn: &AgentTurn) -> Result<Snapshot, JobError> {
    let [tenant, principal, _] = run.scope();
    if tenant != TENANT
        || principal != PRINCIPAL
        || turn.input_key.as_str() != INPUT
        || turn.payload != TEXT.as_bytes()
        || turn.arguments != [21]
    {
        return Err(JobError::InvalidState);
    }
    validate(run, turn)
}

fn permitted(run: &AgentRun, turn: &AgentTurn) -> bool {
    approved_snapshot(run, turn).is_ok()
}

fn recover(run: &AgentRun, turn: &AgentTurn, receipt: &[u8]) -> Result<Checkpoint, JobError> {
    let snapshot = approved_snapshot(run, turn)?;
    let result = u16::from_be_bytes(receipt.try_into().map_err(|_| JobError::InvalidState)?);
    if result != 2 * u16::from(turn.arguments[0]) {
        return Err(JobError::IdempotencyConflict);
    }
    let grant = Grant {
        thread: Some(snapshot.info.root_thread_id.clone()),
        revoked: false,
        receipt: Some((CALL.into(), result)),
    };
    Ok(Checkpoint {
        info: snapshot.info,
        messages: snapshot.messages,
        state: snapshot.state,
        grant,
    })
}

#[test]
fn inconsistent_checkpoint_never_reaches_the_runtime() {
    run(async {
        let slots = Arc::new(Semaphore::new(1));
        let (pending, mut turn) = prepare(&slots, None, None).await.unwrap();
        let scope = pending.stop().await;
        let receipt = 42u16.to_be_bytes();
        assert!(recover(&scope, &turn, &receipt).is_ok());
        assert!(recover(&scope, &turn, &[42]).is_err());
        assert!(matches!(
            recover(&scope, &turn, &43u16.to_be_bytes()),
            Err(JobError::IdempotencyConflict)
        ));
        let other = AgentRun::new(TENANT, PRINCIPAL, "other").unwrap();
        assert!(recover(&other, &turn, &receipt).is_err());
        let original = turn.history.clone();
        for corrupt in [
            |s: &mut Snapshot| s.state.processed_message_ids.clear(),
            |s: &mut Snapshot| s.version += 1,
            |s: &mut Snapshot| s.principal = "someone-else".into(),
            |s: &mut Snapshot| s.messages.push(s.messages[0].clone()),
            |s: &mut Snapshot| s.messages[0].1 = "stale".into(),
            |s: &mut Snapshot| s.info.closed = true,
            |s: &mut Snapshot| {
                let InfinityMessage::ToolCall { call, .. } = &mut s.messages[1].0 else {
                    unreachable!()
                };
                call.function.arguments = json!({"value":22});
            },
        ] {
            let mut snapshot = serde_json::from_slice(&original).unwrap();
            corrupt(&mut snapshot);
            turn.history = serde_json::to_vec(&snapshot).unwrap();
            assert!(!permitted(&scope, &turn));
            assert!(recover(&scope, &turn, &receipt).is_err());
        }
        turn.history = b"{".to_vec();
        assert!(!permitted(&scope, &turn));
        turn.history = vec![0; 65537];
        assert!(matches!(
            recover(&scope, &turn, &receipt),
            Err(JobError::PayloadTooLarge)
        ));
    });
}

async fn reconcile(
    store: &SurrealTurnStore,
    run: &AgentRun,
    key: &EnqueueKey,
    receipt: &[u8],
) -> Result<Deduplication<()>, JobError> {
    let saved = store.get(run, key).await?.ok_or(JobError::NotFound)?;
    if !matches!(
        saved.state,
        ActionState::Dispatched | ActionState::Completed(_)
    ) {
        return Err(JobError::InvalidState);
    }
    // The store treats receipts as opaque. Check the result before it becomes immutable.
    recover(run, &saved.turn, receipt)?;
    store.complete(run, key, receipt).await
}

struct Destination {
    db: surrealdb::Surreal<surrealdb::engine::remote::ws::Client>,
    pause_after_commit: Option<Arc<Notify>>,
}

impl ApprovedTool for Destination {
    type Input = u8;
    type Output = u16;

    fn key(&self) -> JobKey {
        tool_key()
    }

    fn decode(&self, arguments: &[u8]) -> Result<u8, JobError> {
        match arguments {
            [value] => Ok(*value),
            _ => Err(JobError::InvalidState),
        }
    }

    fn permitted(&self, run: &AgentRun, turn: &AgentTurn, input: &u8) -> bool {
        *input == 21 && permitted(run, turn)
    }

    async fn execute(&self, run: &AgentRun, key: &EnqueueKey, input: &u8) -> Result<u16, JobError> {
        if key.as_str() != INPUT {
            return Err(JobError::InvalidPolicy);
        }
        let value = 2 * u16::from(*input);
        self.db
            .query("CREATE $effect SET output = $value")
            .bind(("effect", destination(run)))
            .bind(("value", value))
            .await
            .map_err(|_| JobError::StoreUnavailable)?
            .check()
            .map_err(|_| JobError::StoreUnavailable)?;
        // Hold the response after the independent commit until the host cancels.
        if let Some(committed) = &self.pause_after_commit {
            committed.notify_one();
            std::future::pending::<()>().await;
        }
        Ok(value)
    }

    fn receipt(&self, input: &u8, output: &u16) -> Result<Vec<u8>, JobError> {
        if *output != 2 * u16::from(*input) {
            return Err(JobError::IdempotencyConflict);
        }
        Ok(output.to_be_bytes().to_vec())
    }
}

async fn complete_live(slots: &Arc<Semaphore>, store: &Arc<SurrealTurnStore>, server: &Server) {
    let (pending, turn) = start(slots, store).await.unwrap();
    let nonce = EnqueueKey::new("live-decision").unwrap();
    let approval = Approval {
        run: &pending.run,
        turn: &turn,
        nonce: &nonce,
        expires: SystemTime::now() + Duration::from_secs(60),
    };
    let adapter = ToolAdapter::new(
        Destination {
            db: server.runtime().await,
            pause_after_commit: None,
        },
        1,
        TIMEOUT,
    )
    .unwrap();
    let (_keep, signal) = oneshot::channel();
    assert_eq!(
        adapter
            .invoke(store, &pending.run, &turn.input_key, &approval, signal)
            .await,
        Ok(ToolOutcome::Completed(42))
    );
    let run = pending.stop().await;
    assert_eq!(lookup(server, &run).await, Some(42));
    assert!(
        store.latest(&run).await.unwrap().unwrap().state == ActionState::Completed(vec![0, 42])
    );
}

// Keep the two synthetic runtime inputs separate from the provider requests
// so restart tests can replay the original envelopes through admission.
struct CaptureInputs {
    provider: DurableModel,
    inputs: mpsc::Sender<CompletionRequest>,
}

#[async_trait]
impl CompletionModel for CaptureInputs {
    async fn stream(&self, request: CompletionRequest) -> Result<ModelStream, CompletionError> {
        // Never short-circuit the admission check, even for an oversized input.
        let original = policy::encoded_size(&request).map(|_| request.clone());
        let stream = self.provider.stream(request).await?;
        self.inputs.try_send(original?).map_err(|_| {
            CompletionError::provider(
                infinity_provider_protocol::ErrorClass::Fatal,
                "capture unavailable",
            )
        })?;
        Ok(stream)
    }
}

async fn exercise() {
    let binary = std::env::var_os("MIRA_EXECUTION_SURREAL_BINARY").unwrap();
    let mut server = Server::new(Path::new(&binary)).await;
    let owner = server.owner().await;
    owner
        .query(
            "DEFINE USER worker ON DATABASE PASSWORD 'synthetic-execution-worker' ROLES EDITOR;
        DEFINE TABLE fixture_effect SCHEMAFULL PERMISSIONS NONE;
        DEFINE FIELD output ON fixture_effect TYPE int;",
        )
        .await
        .unwrap()
        .check()
        .unwrap();
    owner.query(AGENT_SCHEMA_V1).await.unwrap().check().unwrap();
    owner
        .query(AGENT_POLICY_SCHEMA_V1)
        .await
        .unwrap()
        .check()
        .unwrap();
    owner
        .query(AGENT_RESPONSE_SCHEMA_V1)
        .await
        .unwrap()
        .check()
        .unwrap();
    drop(owner);
    let slots = Arc::new(Semaphore::new(1));
    let key = EnqueueKey::new(INPUT).unwrap();
    let store = Arc::new(connect(&server).await);
    reconciliation::interrupt(&server, store.clone()).await;
    let interrupted = super::policy::durable_model::cancel_provider(store.clone()).await;
    let hold = store.remaining(&interrupted).await.unwrap().unwrap();
    complete_live(&slots, &store, &server).await;
    let (pending, _) = start(&slots, &store).await.unwrap();
    assert!(matches!(
        start(&slots, &store).await,
        Err(TryAcquireError::NoPermits)
    ));
    // No human decision is needed to cancel a waiting action.
    store.cancel_pending(&pending.run, &key).await.unwrap();
    let cancelled = pending.stop().await;
    assert_eq!(slots.available_permits(), 1);
    // Crash after settlement and before the host persists any checkpoint.
    let (pending, lost) = prepare(&slots, Some(store.clone()), None).await.unwrap();
    drop(lost);
    let run = pending.stop().await;
    let charged = store.remaining(&run).await.unwrap().unwrap();
    assert!(charged.pending.is_none() && charged.calls == 2);
    assert!(store.latest(&run).await.unwrap().is_none());
    drop(store);

    let store = restart(&mut server).await;
    assert!(store.remaining(&interrupted).await.unwrap() == Some(hold));
    assert!(store.latest(&cancelled).await.unwrap().unwrap().state == ActionState::Revoked);
    assert!(matches!(
        store.dispatch(&cancelled, &key, permitted).await,
        Err(JobError::InvalidState)
    ));
    assert!(lookup(&server, &cancelled).await.is_none());
    let store = Arc::new(store);
    reconciliation::reconcile(&server, store.clone()).await;
    let (pending, expected) = prepare(&slots, Some(store.clone()), Some(&run))
        .await
        .unwrap();
    assert!(pending.run == run);
    validate(&run, &expected).unwrap();
    assert_eq!(
        store.reserve_for_approval(&run, &expected).await,
        Ok(Deduplication::Inserted(()))
    );
    pending.stop().await;
    assert!(store.remaining(&run).await.unwrap() == Some(charged));
    assert!(lookup(&server, &run).await.is_none());
    drop(store);
    let store = restart(&mut server).await;
    assert!(store.get(&run, &key).await.unwrap().unwrap().turn == expected);
    let nonce = EnqueueKey::new("operator-decision").unwrap();
    let approval = Approval {
        run: &run,
        turn: &expected,
        nonce: &nonce,
        expires: SystemTime::now() + Duration::from_secs(60),
    };
    let committed = Arc::new(Notify::new());
    let adapter = ToolAdapter::new(
        Destination {
            db: server.runtime().await,
            pause_after_commit: Some(committed.clone()),
        },
        1,
        TIMEOUT,
    )
    .unwrap();
    let (cancel, signal) = oneshot::channel();
    let (outcome, ()) = tokio::join!(
        adapter.invoke(&store, &run, &key, &approval, signal),
        async {
            committed.notified().await;
            cancel.send(()).unwrap();
        }
    );
    assert_eq!(outcome, Ok(ToolOutcome::Interrupted));
    assert_eq!(
        store.cancel_pending(&run, &key).await,
        Err(JobError::InvalidState)
    );
    drop(adapter);
    drop(store);

    // Crash after the effect but before its acknowledgement reaches Mira.
    let store = restart(&mut server).await;
    assert!(matches!(
        store.dispatch(&run, &key, permitted).await,
        Err(JobError::InvalidState)
    ));
    assert!(matches!(
        store
            .dispatch_approved(&run, &key, &approval, permitted)
            .await,
        Err(JobError::InvalidState)
    ));
    let left = store.remaining(&run).await.unwrap().unwrap();
    assert!(left.pending.is_none() && left.calls == 2);
    assert_eq!(
        reconcile(&store, &run, &key, &43u16.to_be_bytes()).await,
        Err(JobError::IdempotencyConflict)
    );
    assert!(store.get(&run, &key).await.unwrap().unwrap().state == ActionState::Dispatched);
    let receipt = lookup(&server, &run).await.unwrap().to_be_bytes();
    assert_eq!(
        reconcile(&store, &run, &key, &receipt).await,
        Ok(Deduplication::Inserted(()))
    );
    drop(store);

    let store = restart(&mut server).await;
    assert_eq!(
        reconcile(&store, &run, &key, &receipt).await,
        Ok(Deduplication::Existing(()))
    );
    let saved = store.get(&run, &key).await.unwrap().unwrap();
    let ActionState::Completed(bytes) = saved.state else {
        panic!("missing receipt")
    };
    let _slot = slots.try_acquire().unwrap();
    let checkpoint = recover(&run, &saved.turn, &bytes).unwrap();
    let store = Arc::new(store);
    let before = store.remaining(&run).await.unwrap().unwrap();
    let admission = Admission::default();
    admission.bind(&run).unwrap();
    let (model, control) = mock_model();
    let provider = DurableModel {
        model,
        store: store.clone(),
        admission: admission.clone(),
    };
    let (inputs, mut captured) = mpsc::channel(2);
    let provider = CaptureInputs { provider, inputs };
    // Even an oversized request must consume its slot before the next
    // admission. It must never enter the two-envelope capture queue.
    admission
        .allow_thread("oversized", vec![Message::user(TEXT)])
        .unwrap();
    let oversized = CompletionRequest {
        preamble: Some("x".repeat(8193)),
        chat_history: vec![Message::user(TEXT)],
        ..Default::default()
    };
    assert!(provider.stream(oversized).await.is_err());
    assert!(captured.try_recv().is_err());
    let requests = restore(
        checkpoint,
        Recovery::Complete,
        (static_model(provider), control),
        |key, history| admission.allow_thread(key, history).unwrap(),
    )
    .await
    .unwrap();
    let after = store.remaining(&run).await.unwrap().unwrap();
    assert_eq!(
        before.calls - after.calls,
        2,
        "both restored rounds must spend the durable budget"
    );
    assert_eq!(after.calls, 0);
    let input = requests
        .iter()
        .map(|req| policy::usage(req, 0).input_tokens as u32)
        .sum::<u32>();
    let output = ("42".len() + "confirmed".len()) as u32;
    assert_eq!(before.tokens - after.tokens, input + output);
    assert_eq!(before.credits - after.credits, input + 2 * output);
    assert!(after.pending.is_none());
    drop(store);

    // Lose the worker again. A new model cannot resend a settled round or
    // exceed the cumulative run limit under a fresh delivery identity.
    let store = Arc::new(restart(&mut server).await);
    reconciliation::replay(store.clone()).await;
    let runtime = [captured.try_recv().unwrap(), captured.try_recv().unwrap()];
    super::policy::durable_model::check_recovery(store.clone(), &run, runtime, requests).await;
    assert!(store.remaining(&run).await.unwrap() == Some(after));
    assert_eq!(lookup(&server, &run).await, Some(42));
}

#[tokio::test]
#[ignore = "requires the approved SurrealDB binary and an isolated loopback environment"]
async fn live_infinity_recovery() {
    timeout(
        Duration::from_secs(30),
        LocalSet::new().run_until(exercise()),
    )
    .await
    .unwrap();
}
