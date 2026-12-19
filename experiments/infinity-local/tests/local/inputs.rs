//! One host-controlled root. Step mode avoids the resident driver's
//! unbounded loopback, subscription, lifecycle and per-thread channels.
use super::*;
use infinity_agent_core::{
    system::{
        AgentSystem, ModelSource, NoDeferral, NoRapHttp, ResolvedModel, StepOutcome, ThreadObserver,
    },
    traits::InputSender,
};
use infinity_provider_protocol::{
    CompletionError, CompletionRequest, ErrorClass, ModelProvider, ModelStream,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{sync::mpsc, task::JoinSet};

type Input<'a> = (InputMessage, &'a str);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Rejection {
    Invalid,
    NoActiveRound,
    Busy,
    Exhausted,
    Closed,
}

// Only the host may submit a verified result. A failed asynchronous tool
// can trigger a fallback even when Infinity swallows the send error.
#[derive(Clone, Default)]
struct NoLoopback(Arc<AtomicBool>);

#[async_trait]
impl InputSender for NoLoopback {
    type Error = std::io::Error;

    async fn send_to_input_queue(&self, _: InputMessage, _: &str) -> Result<(), Self::Error> {
        self.0.store(true, Ordering::Release);
        Err(std::io::ErrorKind::PermissionDenied.into())
    }
}

// Only the host step owns the strong reference. Resolutions share the
// same attempt, and a retained provider cannot borrow the next step's slot.
#[derive(Clone, Default)]
struct CallSlot(Rc<RefCell<Weak<AtomicBool>>>);

impl CallSlot {
    fn open(&self) -> Arc<AtomicBool> {
        let used = Arc::new(AtomicBool::new(false));
        self.0.replace(Arc::downgrade(&used));
        used
    }
}

struct StepModel {
    model: StaticModel,
    root: ThreadId,
    slot: CallSlot,
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[async_trait(?Send)]
impl ModelSource for StepModel {
    async fn resolve(&self, id: &ThreadId<str>) -> Result<ResolvedModel, BoxError> {
        let used = self.slot.0.borrow().clone();
        let active = used.upgrade().ok_or("no active step")?;
        if id != &*self.root {
            active.store(true, Ordering::Relaxed);
            return Err("unexpected step root".into());
        }
        let mut model = self.model.resolve(id).await?;
        model.provider = Arc::new(OneCall {
            provider: model.provider,
            model_id: model.model_id.clone(),
            used,
        });
        Ok(model)
    }
}

struct OneCall {
    provider: Arc<dyn ModelProvider>,
    model_id: String,
    used: Weak<AtomicBool>,
}

#[async_trait]
impl ModelProvider for OneCall {
    async fn list_models(&self) -> Result<Vec<ModelEntry>, BoxError> {
        self.provider.list_models().await
    }

    async fn invoke_model(
        &self,
        id: &str,
        request: CompletionRequest,
    ) -> Result<ModelStream, CompletionError> {
        // Consume before checking the model ID. Even a mismatch spends
        // admission. The upstream single-model provider ignores this ID.
        if !self
            .used
            .upgrade()
            .is_some_and(|used| !used.swap(true, Ordering::Relaxed))
            || id != self.model_id
        {
            return Err(CompletionError::provider(
                ErrorClass::Fatal,
                "step invocation denied",
            ));
        }
        self.provider.invoke_model(id, request).await
    }
}

struct Completion {
    root: ThreadId,
    signal: mpsc::Sender<()>,
    invalid: std::cell::Cell<bool>,
}

impl ThreadObserver for Completion {
    type SubscribeRequest = ();

    fn on_event(&self, id: &ThreadId<str>, event: &AgentEvent) {
        // Infinity reports provider errors and retry attempts as Info, even
        // when it subsequently emits CompletionFinished. Never parse that text.
        if id != &*self.root
            || matches!(event, AgentEvent::Info { .. })
            || (matches!(event, AgentEvent::CompletionFinished { .. })
                && self.signal.try_send(()).is_err())
        {
            self.invalid.set(true);
        }
    }
}

type System = AgentSystem<InMemoryConversationStore, InMemoryStateStore, NoLoopback, NoRapHttp>;

enum State {
    Ready(System),
    Active {
        task: JoinSet<Option<System>>,
        completion: mpsc::Receiver<()>,
    },
    Closed,
}

pub(super) struct RootInputs {
    id: ThreadId,
    state: State,
    slot: CallSlot,
    remaining: u8,
}

impl RootInputs {
    pub(super) fn new(
        id: ThreadId,
        history: InMemoryConversationStore,
        state: InMemoryStateStore,
        model: StaticModel,
        tool: Option<Double>,
    ) -> Self {
        let slot = CallSlot::default();
        let source = StepModel {
            model,
            root: id.clone(),
            slot: slot.clone(),
        };
        let mut builder = AgentSystemBuilder::new(history, state, source, NoLoopback::default())
            .without_builtin_tools();
        if let Some(tool) = tool {
            builder = builder.tool(Box::new(tool));
        }
        Self {
            id,
            state: State::Ready(builder.build()),
            slot,
            remaining: 2,
        }
    }

    pub(super) fn is_closed(&self) -> bool {
        matches!(self.state, State::Closed)
    }

    pub(super) async fn shutdown(&mut self) {
        if let State::Active { mut task, .. } = std::mem::replace(&mut self.state, State::Closed) {
            task.shutdown().await;
        }
    }

    fn validate(&self, (message, key): &Input<'_>) -> Result<(), Rejection> {
        if key.is_empty()
            || key.len() > 128
            || !key.bytes().all(|b| b.is_ascii_graphic())
            || message.group_id != self.id
            || message.metadata.is_some()
            || message.synthetic.is_some()
            || message.display_as.is_some()
            || message.subscription
        {
            return Err(Rejection::Invalid);
        }
        match &message.content {
            InputMessageContent::User(UserContent::Text(_)) => {}
            InputMessageContent::User(UserContent::ToolResult(result))
                if result.id == CALL
                    && result.call_id.is_none()
                    && matches!(result.content.as_slice(), [ToolResultContent::Text(_)]) => {}
            _ => return Err(Rejection::Invalid),
        }
        policy::encoded_size(message)
            .map(|_| ())
            .map_err(|_| Rejection::Invalid)
    }

    // Only the trusted recovery driver supplies a known duplicate, immediately
    // before the fresh input. Check both before issuing the model slot.
    pub(super) async fn submit(
        &mut self,
        fresh: Input<'_>,
        redelivery: Option<Input<'_>>,
        admit: impl FnOnce(),
    ) -> Result<(), Rejection> {
        if matches!(self.state, State::Closed) {
            return Err(Rejection::Closed);
        }
        if matches!(self.state, State::Active { .. }) {
            return Err(Rejection::Busy);
        }
        if self.remaining == 0 {
            return Err(Rejection::Exhausted);
        }
        self.validate(&fresh)?;
        if let Some(prior) = &redelivery {
            self.validate(prior)?;
            if prior.1 == fresh.1 {
                return Err(Rejection::Invalid);
            }
        }

        let State::Ready(mut system) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(Rejection::Closed);
        };
        self.remaining -= 1;
        let batch = redelivery
            .into_iter()
            .chain([fresh])
            .map(|(message, key)| (message, key.to_owned()))
            .collect();
        let (signal, completion) = mpsc::channel(1);
        let observer = Completion {
            root: self.id.clone(),
            signal,
            invalid: false.into(),
        };
        let mut task = JoinSet::new();
        admit();
        let used = self.slot.open();
        task.spawn_local(async move {
            let outcomes = {
                let mut defer = NoDeferral;
                let mut step = std::pin::pin!(system.step(batch, &observer, &mut defer));
                // The observer runs inline. Stop at the first yield after a
                // diagnostic, before Infinity can wake for a delayed retry.
                let guarded = std::future::poll_fn(|cx| {
                    let result = step.as_mut().poll(cx);
                    if observer.invalid.get() {
                        std::task::Poll::Ready(None)
                    } else {
                        result.map(Result::ok)
                    }
                });
                timeout(Duration::from_secs(4), guarded).await.ok()??
            };
            if !used.load(Ordering::Relaxed) || system.sender().0.load(Ordering::Acquire)
                || !matches!(outcomes.as_slice(), [(id, StepOutcome::Completed { .. })] if id == &observer.root)
            {
                return None;
            }
            Some(system)
        });
        self.state = State::Active { task, completion };
        Ok(())
    }

    pub(super) async fn finish(&mut self) -> Result<(), Rejection> {
        // Moving out the JoinSet aborts its single task if this wait is dropped.
        let (mut task, mut completion) = match std::mem::replace(&mut self.state, State::Closed) {
            State::Closed => return Err(Rejection::Closed),
            ready @ State::Ready(_) => {
                self.state = ready;
                return Err(Rejection::NoActiveRound);
            }
            State::Active { task, completion } => (task, completion),
        };
        let Some(Ok(Some(system))) = task.join_next().await else {
            return Err(Rejection::Closed);
        };
        completion.try_recv().map_err(|_| Rejection::Closed)?;
        self.state = State::Ready(system);
        Ok(())
    }
}

#[path = "inputs/tests.rs"]
mod tests;
