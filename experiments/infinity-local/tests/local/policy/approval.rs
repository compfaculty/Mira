//! A trusted host owns one approval slot for a single synthetic action.
//! The model cannot select the actor, nonce, expiry or tool version.
use super::*;
use infinity_provider_protocol::ToolCall;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};
use tokio::{sync::mpsc, time::Instant};

#[derive(Clone, PartialEq, Eq)]
struct Action {
    tenant: &'static str,
    principal: &'static str,
    thread: ThreadId,
    tool: &'static str,
    version: u32,
    value: u8,
    nonce: u64,
}

struct Approval {
    action: Action,
    expires: Instant,
    spent: AtomicBool,
}

impl Approval {
    fn consume(&self, action: &Action, now: Instant) -> bool {
        self.action == *action
            && now < self.expires
            && self
                .spent
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }
}

#[derive(Clone)]
struct ApprovedDouble {
    inner: Double,
    decision: Arc<OnceLock<Approval>>,
    tenant: &'static str,
    principal: &'static str,
    nonce: u64,
}

#[async_trait]
impl Tool<ChannelSender> for ApprovedDouble {
    fn name(&self) -> &str {
        Tool::<ChannelSender>::name(&self.inner)
    }
    fn description(&self) -> &str {
        Tool::<ChannelSender>::description(&self.inner)
    }
    fn parameters(&self) -> Value {
        Tool::<ChannelSender>::parameters(&self.inner)
    }

    async fn execute(
        &self,
        args: Value,
        id: ToolCallId,
        provider: Option<ProviderCallId>,
        context: &ToolContext<ChannelSender>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let parsed: Arguments = serde_json::from_value(args.clone())?;
        let requested = Action {
            tenant: self.tenant,
            principal: self.principal,
            thread: context.group_id.clone(),
            tool: ACTION,
            version: 1,
            value: parsed.value,
            nonce: self.nonce,
        };
        if !self
            .decision
            .get()
            .is_some_and(|d| d.consume(&requested, Instant::now()))
        {
            return Err("approval denied".into());
        }
        // The underlying tool still checks the live grant. Failure never
        // reinstates the approval, even if delivery becomes ambiguous.
        self.inner.execute(args, id, provider, context).await
    }
}

fn action(thread: ThreadId) -> Action {
    Action {
        tenant: "fixture",
        principal: "operator",
        thread,
        tool: ACTION,
        version: 1,
        value: 21,
        nonce: 17,
    }
}

#[test]
fn approval_binds_every_field_and_excludes_the_expiry_instant() {
    let original = action("run".into());
    let now = Instant::now();
    let approval = Approval {
        action: original.clone(),
        expires: now + Duration::from_secs(1),
        spent: AtomicBool::new(false),
    };
    for changed in [
        Action {
            tenant: "other",
            ..original.clone()
        },
        Action {
            principal: "other",
            ..original.clone()
        },
        Action {
            thread: "other".into(),
            ..original.clone()
        },
        Action {
            tool: "other",
            ..original.clone()
        },
        Action {
            version: 2,
            ..original.clone()
        },
        Action {
            value: 22,
            ..original.clone()
        },
        Action {
            nonce: 18,
            ..original.clone()
        },
    ] {
        assert!(!approval.consume(&changed, now));
    }
    assert!(!approval.consume(&original, approval.expires));
    assert!(!approval.spent.load(Ordering::Acquire));
}

fn send_call(control: &mut MockModelController, request: &CompletionRequest, id: &str, value: u8) {
    let args = json!({"value":value});
    let call = ToolCall::new(id, ACTION, args.clone());
    let bytes = encoded_size(&call).unwrap();
    control.send_tool_call(id, ACTION, args);
    control.finish_with_usage(Some(usage(request, bytes)));
}

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Expired,
    Changed,
    Replay,
}

async fn check(scenario: Scenario) {
    let (model, mut control) = metered(RUN_LIMIT);
    let (tx, mut calls) = mpsc::channel(1);
    let tool = ApprovedDouble {
        inner: Double {
            pending: Some(tx),
            ..Default::default()
        },
        decision: Arc::new(OnceLock::new()),
        tenant: "fixture",
        principal: "operator",
        nonce: 17,
    };
    let system = AgentSystemBuilder::new_local(
        InMemoryConversationStore::new(),
        InMemoryStateStore::new(),
        static_model(model.clone()),
    )
    .without_builtin_tools()
    .tools(vec![Box::new(tool.clone()) as Box<dyn Tool<ChannelSender>>])
    .start();
    let mut thread = system.thread_builder().launch().await;
    let id = thread.thread_id().to_owned();
    tool.inner.grant.lock().unwrap().thread = Some(id.clone());
    thread.send_user_text("double 21").await.unwrap();
    let request = control.next_request().await;
    assert_eq!(request.max_tokens, Some(OUTPUT_CAP));
    let expires = if scenario == Scenario::Expired {
        Instant::now()
    } else {
        Instant::now() + Duration::from_secs(30)
    };
    assert!(
        tool.decision
            .set(Approval {
                action: action(id.clone()),
                expires,
                spent: AtomicBool::new(false)
            })
            .is_ok()
    );
    send_call(
        &mut control,
        &request,
        CALL,
        if scenario == Scenario::Changed {
            22
        } else {
            21
        },
    );
    finish(&mut thread).await;
    if scenario == Scenario::Replay {
        let (call, value) = calls.recv().await.unwrap();
        assert_eq!((call, value), (CALL.into(), 21));
        // Empty the queue and keep the live grant. Only nonce consumption
        // prevents a second dispatch under a fresh provider call ID.
        thread
            .send(
                InputMessage {
                    group_id: id,
                    content: InputMessageContent::User(UserContent::ToolResult(ToolResult {
                        id: CALL.into(),
                        call_id: None,
                        content: vec![ToolResultContent::text("42")],
                    })),
                    metadata: None,
                    synthetic: None,
                    display_as: None,
                    subscription: false,
                },
                "result-1",
            )
            .await
            .unwrap();
        let next = control.next_request().await;
        send_call(&mut control, &next, "call-2", 21);
        finish(&mut thread).await;
    }
    // A generic failure reaches the next model request only after denial.
    let retry = control.next_request().await;
    assert!(
        matches!(retry.chat_history.last(), Some(Message::User {content})
        if matches!(content.first(), Some(UserContent::ToolResult(result))
            if result.content == [ToolResultContent::text("Error: Tool call failed")]))
    );
    assert!(matches!(
        calls.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
    control.send_text("stop");
    control.finish_with_usage(Some(usage(&retry, 4)));
    finish(&mut thread).await;
    system.shutdown().await;
    assert_eq!(
        tool.decision.get().unwrap().spent.load(Ordering::Acquire),
        scenario == Scenario::Replay
    );
    assert!(
        model
            .budget
            .lock()
            .unwrap()
            .rounds
            .iter()
            .all(|round| round.settled.is_some())
    );
}

#[test]
fn expired_or_changed_approval_never_dispatches() {
    run(async {
        check(Scenario::Expired).await;
        check(Scenario::Changed).await;
    });
}

#[test]
fn replay_with_a_new_provider_id_does_not_dispatch_twice() {
    run(check(Scenario::Replay));
}
