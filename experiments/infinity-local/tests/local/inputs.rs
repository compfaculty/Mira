//! Exclusive host ingress for one synthetic root. Infinity's send only
//! acknowledges enqueue, and duplicate inputs can produce no event at all.
use super::*;

type Input<'a> = (InputMessage, &'a str);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Rejection {
    Invalid,
    NoActiveRound,
    Busy,
    Exhausted,
    Closed,
}

enum State {
    Ready,
    Active,
    Closed,
}

pub(super) struct RootInputs {
    thread: ThreadHandle,
    state: State,
    // Completion events have no input ID. Keep a hard lifetime limit even
    // if an unexpected internal completion appears on the event stream.
    remaining: u8,
}

impl RootInputs {
    pub(super) fn new(thread: ThreadHandle) -> Self {
        Self {
            thread,
            state: State::Ready,
            remaining: 2,
        }
    }

    pub(super) fn events_closed(&self) -> bool {
        self.thread.events.is_closed()
    }

    fn validate(&self, (message, key): &Input<'_>) -> Result<(), Rejection> {
        if key.is_empty()
            || key.len() > 128
            || !key.bytes().all(|b| b.is_ascii_graphic())
            || &*message.group_id != self.thread.thread_id()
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
        if self.events_closed() || matches!(self.state, State::Closed) {
            return Err(Rejection::Closed);
        }
        if matches!(self.state, State::Active) {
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

        // A partial or cancelled send cannot safely be retried on this handle.
        self.state = State::Closed;
        self.remaining -= 1;
        admit();
        for (message, key) in redelivery.into_iter().chain([fresh]) {
            self.thread
                .send(message, key)
                .await
                .map_err(|_| Rejection::Closed)?;
        }
        self.state = State::Active;
        Ok(())
    }

    pub(super) async fn finish(&mut self) -> Result<(), Rejection> {
        match self.state {
            State::Closed => return Err(Rejection::Closed),
            State::Ready => return Err(Rejection::NoActiveRound),
            State::Active => {}
        }
        // Dropping the wait also leaves the handle closed to new input.
        self.state = State::Closed;
        let completed = timeout(Duration::from_secs(4), async {
            while let Some(event) = self.thread.recv().await {
                if matches!(event, AgentEvent::CompletionFinished { .. }) {
                    return true;
                }
            }
            false
        })
        .await;
        if !matches!(completed, Ok(true)) {
            return Err(Rejection::Closed);
        }
        self.state = State::Ready;
        Ok(())
    }
}

#[test]
fn pending_round_rejects_more_input() {
    run(async {
        let (model, mut control) = model();
        let system = AgentSystemBuilder::new_local(
            InMemoryConversationStore::new(),
            InMemoryStateStore::new(),
            model,
        )
        .without_builtin_tools()
        .start();
        let thread = system.thread_builder().launch().await;
        let id = thread.thread_id().to_owned();
        let input = |text| (InputMessage::user_text(id.clone(), text), text);
        let mut inputs = RootInputs::new(thread);
        inputs.submit(input("first"), None, || {}).await.unwrap();
        control.next_request().await;
        for _ in 0..64 {
            assert_eq!(
                inputs
                    .submit(input("extra"), None, || panic!("unexpected admission"))
                    .await,
                Err(Rejection::Busy)
            );
        }
        control.send_text("done");
        control.finish();
        inputs.finish().await.unwrap();
        assert_eq!(inputs.finish().await, Err(Rejection::NoActiveRound));
        inputs.submit(input("second"), None, || {}).await.unwrap();
        let next = control.next_request().await;
        assert_eq!(
            next.chat_history,
            [
                Message::user("first"),
                Message::assistant("done"),
                Message::user("second")
            ]
        );
        control.send_text("done");
        control.finish();
        inputs.finish().await.unwrap();
        assert_eq!(
            inputs
                .submit(input("third"), None, || panic!("budget bypass"))
                .await,
            Err(Rejection::Exhausted)
        );
        system.shutdown().await;
        assert!(control.try_next_request().is_none());
        assert!(inputs.events_closed());
        assert_eq!(
            inputs
                .submit(input("late"), None, || panic!("shutdown"))
                .await,
            Err(Rejection::Closed)
        );
    });
}

#[test]
fn invalid_batch_and_cancelled_wait_do_not_admit_more_work() {
    use futures_util::FutureExt;
    run(async {
        let (model, mut control) = model();
        let system = AgentSystemBuilder::new_local(
            InMemoryConversationStore::new(),
            InMemoryStateStore::new(),
            model,
        )
        .without_builtin_tools()
        .start();
        let thread = system.thread_builder().launch().await;
        let id = thread.thread_id().to_owned();
        let msg = || InputMessage::user_text(id.clone(), "wait");
        let mut inputs = RootInputs::new(thread);
        let mut multi = msg();
        multi.content = InputMessageContent::User(UserContent::ToolResult(ToolResult {
            id: CALL.into(),
            call_id: None,
            content: vec![
                ToolResultContent::text("42"),
                ToolResultContent::text("extra"),
            ],
        }));
        let mut metadata = msg();
        metadata.metadata = Some(json!({}));
        for invalid in [
            (multi, "multi"),
            (metadata, "metadata"),
            (msg(), ""),
            (msg(), "bad key"),
            (msg(), "wait"),
            (InputMessage::user_text("other", "wait"), "key"),
            (InputMessage::user_text(id.clone(), "x".repeat(8193)), "key"),
        ] {
            assert_eq!(
                inputs
                    .submit((msg(), "wait"), Some(invalid), || panic!("invalid batch"))
                    .await,
                Err(Rejection::Invalid)
            );
        }
        inputs.submit((msg(), "wait"), None, || {}).await.unwrap();
        assert_eq!(
            control.next_request().await.chat_history,
            [Message::user("wait")]
        );
        assert!(inputs.finish().now_or_never().is_none());
        assert_eq!(
            inputs
                .submit((msg(), "retry"), None, || panic!("cancelled"))
                .await,
            Err(Rejection::Closed)
        );
        system.shutdown().await;
        assert!(inputs.events_closed());
        assert!(control.try_next_request().is_none());
    });
}

#[test]
fn duplicate_without_a_completion_closes_ingress_at_deadline() {
    run(async {
        let (model, mut control) = model();
        let system = AgentSystemBuilder::new_local(
            InMemoryConversationStore::new(),
            InMemoryStateStore::new(),
            model,
        )
        .without_builtin_tools()
        .start();
        let thread = system.thread_builder().launch().await;
        let id = thread.thread_id().to_owned();
        let input = || (InputMessage::user_text(id.clone(), "once"), "same-id");
        let mut inputs = RootInputs::new(thread);
        inputs.submit(input(), None, || {}).await.unwrap();
        control.next_request().await;
        control.send_text("done");
        control.finish();
        inputs.finish().await.unwrap();
        inputs.submit(input(), None, || {}).await.unwrap();
        assert_eq!(inputs.finish().await, Err(Rejection::Closed));
        assert!(!inputs.events_closed());
        assert_eq!(
            inputs.submit(input(), None, || panic!("timeout")).await,
            Err(Rejection::Closed)
        );
        assert!(control.try_next_request().is_none());
        system.shutdown().await;
    });
}
