//! Single-thread, synthetic conformance probe. No production provider or external tools.
#![forbid(unsafe_code)]

#[cfg(feature = "durable")]
#[path = "local/durable.rs"]
mod durable;
#[cfg(feature = "durable")]
#[path = "../../../crates/mira-execution/tests/support/server.rs"]
mod server;

#[path = "local/inputs.rs"]
mod inputs;
use inputs::RootInputs;

#[path = "local/policy.rs"]
mod policy;

use async_trait::async_trait;
use infinity_agent_core::{
    message::{InfinityMessage, InputMessage, InputMessageContent},
    stores::{InMemoryConversationStore, InMemoryStateStore, ThreadInfo, ThreadState},
    system::{
        AgentEvent, AgentSystemBuilder, StaticModel,
        local::{ChannelSender, ThreadHandle},
    },
    tools::{Tool, ToolContext},
};
use infinity_provider_protocol::{
    ModelEntry, SingleModelProvider,
    message::{Message, ToolResult, ToolResultContent, UserContent},
    mock::{MockModelController, mock_model},
};
use rap_protocol::{ProviderCallId, ThreadId, ToolCallId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{task::LocalSet, time::timeout};

const ACTION: &str = "double";
const CALL: &str = "call-1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    value: u8,
}

// One trusted, single-use grant for this synthetic run. Provider IDs only
// correlate results. They never grant permission or replenish the budget.
#[derive(Default, Serialize, Deserialize)]
struct Grant {
    thread: Option<ThreadId>,
    revoked: bool,
    receipt: Option<(ToolCallId, u16)>,
}

#[derive(Clone, Default)]
struct Double {
    grant: Arc<Mutex<Grant>>,
    // In durable mode hand the validated request back to the host before any effect.
    pending: Option<tokio::sync::mpsc::Sender<(ToolCallId, u8)>>,
}

#[async_trait]
impl Tool<ChannelSender> for Double {
    fn name(&self) -> &str {
        ACTION
    }
    fn description(&self) -> &str {
        "Double an unsigned byte."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{"value":{"type":"integer","minimum":0,"maximum":255}},
            "required":["value"],"additionalProperties":false})
    }

    async fn execute(
        &self,
        args: Value,
        id: ToolCallId,
        _: Option<ProviderCallId>,
        context: &ToolContext<ChannelSender>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let args: Arguments = serde_json::from_value(args)?;
        let mut grant = self.grant.lock().unwrap();
        if grant.thread.as_ref() != Some(&context.group_id) || grant.revoked {
            return Err("denied".into());
        }
        if grant.receipt.is_some() {
            return Err("budget exhausted".into());
        }
        if let Some(queue) = &self.pending {
            queue.try_send((id, args.value)).map_err(|_| "busy")?;
        } else {
            grant.receipt = Some((id, 2 * u16::from(args.value)));
        }
        Ok(())
    }
}

fn model() -> (StaticModel, MockModelController) {
    let (model, control) = mock_model();
    (static_model(model), control)
}

fn static_model(model: impl infinity_provider_protocol::CompletionModel + 'static) -> StaticModel {
    let entry = ModelEntry {
        model_id: "offline".into(),
        display_name: "Offline".into(),
        context_window: 8192,
        max_output_tokens: Some(128),
        supports_image_input: false,
    };
    let provider = SingleModelProvider::new(entry.clone(), model);
    StaticModel::from_entry(Arc::new(provider), &entry)
}

async fn finish(thread: &mut ThreadHandle) {
    while let Some(event) = thread.recv().await {
        if matches!(event, AgentEvent::CompletionFinished { .. }) {
            return;
        }
    }
    panic!("driver closed before finishing the round");
}

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    info: ThreadInfo,
    messages: Vec<(InfinityMessage, String)>,
    state: ThreadState,
    grant: Grant,
}

async fn dispatch_and_exit() {
    let (model, mut control) = model();
    let history = InMemoryConversationStore::new();
    let state = InMemoryStateStore::new();
    let tool = Double::default();
    let system = AgentSystemBuilder::new_local(history.clone(), state.clone(), model)
        .without_builtin_tools()
        .tools(vec![Box::new(tool.clone()) as Box<dyn Tool<ChannelSender>>])
        .start();
    let mut thread = system.thread_builder().launch().await;
    tool.grant.lock().unwrap().thread = Some(thread.thread_id().to_owned());
    thread
        .send(
            InputMessage::user_text(thread.thread_id().to_owned(), "double 21"),
            "input-1",
        )
        .await
        .unwrap();
    let request = control.next_request().await;
    assert_eq!(request.tools.len(), 1);
    assert_eq!(request.tools[0].name, ACTION);
    control.send_tool_call(CALL, ACTION, json!({"value":21}));
    control.finish();
    finish(&mut thread).await;
    let id = thread.thread_id();
    let snapshot = Checkpoint {
        info: history.thread_info(id).unwrap(),
        messages: history.thread_messages(id).unwrap(),
        state: state.thread_state(id),
        grant: std::mem::take(&mut *tool.grant.lock().unwrap()),
    };
    assert!(snapshot.state.processed_message_ids.contains("input-1"));
    assert_eq!(snapshot.grant.receipt, Some((CALL.into(), 42)));
    assert!(
        matches!(snapshot.messages.last(), Some((InfinityMessage::ToolCall { call, .. }, _)) if call.id == CALL)
    );
    let bytes = serde_json::to_vec(&snapshot).unwrap();
    assert!(bytes.len() <= 65536);
    let mut file = fs::File::create_new("checkpoint.json").unwrap();
    file.write_all(&bytes).unwrap();
    file.sync_all().unwrap();
    // Leave a pending result in the live driver. Do not drain or shut down.
    std::process::exit(42);
}

#[derive(PartialEq)]
enum Recovery {
    Complete,
    LostInputId,
}

async fn restore(
    mut snapshot: Checkpoint,
    recovery: Recovery,
    (model, mut control): (StaticModel, MockModelController),
    admit: impl Fn(&'static str, Vec<Message>),
) -> Option<[infinity_provider_protocol::CompletionRequest; 2]> {
    if recovery == Recovery::LostInputId {
        // Simulate history append succeeding but the separate state write failing.
        assert!(snapshot.state.processed_message_ids.remove("input-1"));
    }
    let history = InMemoryConversationStore::new();
    let state = InMemoryStateStore::new();
    let id = snapshot.info.root_thread_id.clone();
    assert_eq!(snapshot.grant.thread.as_ref(), Some(&id));
    let (call, value) = snapshot.grant.receipt.clone().unwrap();
    // In the durable path the host has validated this checkpoint and receipt.
    // Build expectations before handing the conversation back to Infinity.
    let mut expected: Vec<Message> = snapshot
        .messages
        .iter()
        .flat_map(|(message, _)| message.clone().into_messages())
        .collect();
    history.set_thread_info(&id, snapshot.info);
    history.set_thread_messages(&id, snapshot.messages);
    state.set_thread_state(&id, snapshot.state);
    let tool = Double {
        grant: Arc::new(Mutex::new(snapshot.grant)),
        pending: None,
    };
    let system = AgentSystemBuilder::new_local(history.clone(), state.clone(), model)
        .without_builtin_tools()
        .tools(vec![Box::new(tool.clone()) as Box<dyn Tool<ChannelSender>>])
        .start();
    let thread = system.thread_handle(&id).await.unwrap().unwrap();
    assert!(
        matches!(thread.replay().history.last(), Some(InfinityMessage::ToolCall { call: pending, .. })
        if pending.id == call.to_string() && pending.function.name == ACTION)
    );
    let mut inputs = RootInputs::new(thread);
    let original_input = (InputMessage::user_text(id.clone(), "double 21"), "input-1");
    if recovery == Recovery::LostInputId {
        inputs.submit(original_input, None, || {}).await.unwrap();
        let request = timeout(Duration::from_secs(4), control.next_request())
            .await
            .expect("restored provider request");
        let original = Message::user("double 21");
        assert_eq!(
            request
                .chat_history
                .iter()
                .filter(|m| **m == original)
                .count(),
            2
        );
        control.send_text("interrupted");
        control.finish();
        inputs.finish().await.unwrap();
        system.shutdown().await;
        return None;
    }
    let result = ToolResult {
        id: call.to_string(),
        call_id: None,
        content: vec![ToolResultContent::text(value.to_string())],
    };
    let response = InputMessage {
        content: InputMessageContent::User(UserContent::ToolResult(result.clone())),
        group_id: id.clone(),
        metadata: None,
        synthetic: None,
        display_as: None,
        subscription: false,
    };
    expected.push(Message::User {
        content: vec![UserContent::ToolResult(result.clone())],
    });
    inputs
        .submit((response.clone(), "result-1"), Some(original_input), || {
            admit("result-1", expected.clone())
        })
        .await
        .unwrap();
    let request = timeout(Duration::from_secs(4), control.next_request())
        .await
        .expect("restored provider request");
    assert!(
        matches!(request.chat_history.last(), Some(Message::User { content })
        if content == &[UserContent::ToolResult(result)])
    );
    let original = Message::user("double 21");
    assert_eq!(
        request
            .chat_history
            .iter()
            .filter(|m| **m == original)
            .count(),
        1
    );
    control.send_text("42");
    control.finish_with_usage(Some(policy::usage(&request, 2)));
    let result_request = request;
    inputs.finish().await.unwrap();
    // Infinity stores result identity in history, separately from input IDs.
    assert!(
        history
            .thread_messages(&id)
            .unwrap()
            .iter()
            .any(|(message, _)| message
                .tool_result()
                .is_some_and(|result| result.id == CALL))
    );
    // A fresh input is a barrier behind the redelivery on the same queue.
    // The synthetic host supplied the preceding assistant reply itself.
    expected.push(Message::assistant("42"));
    expected.push(Message::user("confirm"));
    inputs
        .submit(
            (InputMessage::user_text(id.clone(), "confirm"), "input-2"),
            Some((response, "result-redelivery")),
            || admit("input-2", expected),
        )
        .await
        .unwrap();
    let request = timeout(Duration::from_secs(4), control.next_request())
        .await
        .expect("restored provider request");
    assert_eq!(request.chat_history.last(), Some(&Message::user("confirm")));
    control.send_text("confirmed");
    control.finish_with_usage(Some(policy::usage(&request, 9)));
    inputs.finish().await.unwrap();
    system.shutdown().await;
    assert!(control.try_next_request().is_none());
    let messages = history.thread_messages(&id).unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|(m, _)| m.tool_result().is_some())
            .count(),
        1
    );
    assert_eq!(tool.grant.lock().unwrap().receipt, Some((CALL.into(), 42)));
    Some([result_request, request])
}

fn run(future: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            timeout(Duration::from_secs(5), LocalSet::new().run_until(future))
                .await
                .unwrap();
        });
}

#[test]
fn restart_with_pending_result() {
    const CHILD: &str = "MIRA_INFINITY_SNAPSHOT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        run(dispatch_and_exit());
        unreachable!();
    }
    let dir = std::env::temp_dir().join(format!("mira-infinity-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    // GNU timeout also covers synchronous I/O outside Tokio on the Linux fixture.
    let status = Command::new("timeout")
        .args(["--kill-after=2s", "10s"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "restart_with_pending_result"])
        .current_dir(&dir)
        .env(CHILD, "1")
        .status()
        .unwrap();
    let path = dir.join("checkpoint.json");
    let bytes = fs::read(&path);
    if bytes.is_ok() {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(dir).unwrap();
    assert_eq!(status.code(), Some(42));
    let bytes = bytes.unwrap();
    for recovery in [Recovery::Complete, Recovery::LostInputId] {
        run(async {
            let complete = recovery == Recovery::Complete;
            let restored = restore(
                serde_json::from_slice(&bytes).unwrap(),
                recovery,
                model(),
                |_, _| {},
            )
            .await;
            assert_eq!(restored.is_some(), complete);
        });
    }
}

#[test]
fn dispatch_checks_live_permission_schema_and_budget() {
    run(async {
        let (model, mut control) = model();
        let tool = Double::default();
        let system = AgentSystemBuilder::new_local(
            InMemoryConversationStore::new(),
            InMemoryStateStore::new(),
            model,
        )
        .without_builtin_tools()
        .tools(vec![Box::new(tool.clone()) as Box<dyn Tool<ChannelSender>>])
        .start();
        let mut thread = system.thread_builder().launch().await;
        let id = thread.thread_id().to_owned();
        for (case, args) in [
            ("wrong-thread", json!({"value":1})),
            ("revoked", json!({"value":2})),
            ("extra", json!({"value":3,"approved":true})),
            ("overflow", json!({"value":256})),
            ("spent", json!({"value":4})),
        ] {
            let prior = (case == "spent").then(|| (CALL.into(), 42));
            *tool.grant.lock().unwrap() = Grant {
                thread: Some(if case == "wrong-thread" {
                    "elsewhere".into()
                } else {
                    id.clone()
                }),
                revoked: false,
                receipt: prior.clone(),
            };
            thread.send_user_text("try").await.unwrap();
            control.next_request().await;
            // Revoke after the model received the schema, before dispatch.
            tool.grant.lock().unwrap().revoked = case == "revoked";
            control.send_tool_call(case, ACTION, args);
            control.finish();
            finish(&mut thread).await;
            let retry = control.next_request().await;
            assert!(
                matches!(retry.chat_history.last(), Some(Message::User {content})
                if matches!(content.first(), Some(UserContent::ToolResult(result)) if result.id == case
                    && result.content == [ToolResultContent::text("Error: Tool call failed")]))
            );
            assert_eq!(tool.grant.lock().unwrap().receipt, prior);
            control.send_text("stopped");
            control.finish();
            finish(&mut thread).await;
        }
        system.shutdown().await;
    });
}

#[test]
fn shutdown_cancels_pending_model_stream() {
    run(async {
        let (model, mut control) = model();
        let history = InMemoryConversationStore::new();
        let system =
            AgentSystemBuilder::new_local(history.clone(), InMemoryStateStore::new(), model)
                .without_builtin_tools()
                .start();
        let thread = system.thread_builder().launch().await;
        thread.send_user_text("wait").await.unwrap();
        assert!(control.next_request().await.tools.is_empty());
        system.shutdown().await;
        assert!(thread.events.is_closed());
        assert!(control.try_next_request().is_none());
        assert!(
            history
                .thread_messages(thread.thread_id())
                .unwrap_or_default()
                .iter()
                .all(|(m, _)| matches!(m, InfinityMessage::User { .. }))
        );
    });
}
