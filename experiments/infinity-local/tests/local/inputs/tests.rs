use super::*;

fn fixture(model: StaticModel) -> (ThreadId, RootInputs) {
    let id: ThreadId = "root".into();
    let inputs = RootInputs::new(
        id.clone(),
        InMemoryConversationStore::new(),
        InMemoryStateStore::new(),
        model,
        None,
    );
    (id, inputs)
}

#[test]
fn pending_round_rejects_more_input() {
    run(async {
        let (model, mut control) = model();
        let (id, mut inputs) = fixture(model);
        let input = |text| (InputMessage::user_text(id.clone(), text), text);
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
        inputs.shutdown().await;
        assert!(control.try_next_request().is_none());
        assert!(inputs.is_closed());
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
        let (id, mut inputs) = fixture(model);
        let msg = || InputMessage::user_text(id.clone(), "wait");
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
        inputs.shutdown().await;
        assert!(inputs.is_closed());
        assert!(control.try_next_request().is_none());
    });
}

#[test]
fn skipped_duplicate_closes_ingress() {
    run(async {
        let (model, mut control) = model();
        let (id, mut inputs) = fixture(model);
        let input = || (InputMessage::user_text(id.clone(), "once"), "same-id");
        inputs.submit(input(), None, || {}).await.unwrap();
        control.next_request().await;
        control.send_text("done");
        control.finish();
        inputs.finish().await.unwrap();
        inputs.submit(input(), None, || {}).await.unwrap();
        assert_eq!(inputs.finish().await, Err(Rejection::Closed));
        assert!(inputs.is_closed());
        assert_eq!(
            inputs.submit(input(), None, || panic!("duplicate")).await,
            Err(Rejection::Closed)
        );
        assert!(control.try_next_request().is_none());
        inputs.shutdown().await;
    });
}

#[test]
fn stalled_observer_keeps_only_one_completion() {
    run(async {
        let (model, mut control) = model();
        let (id, mut inputs) = fixture(model);
        inputs
            .submit((InputMessage::user_text(id, "wait"), "key"), None, || {})
            .await
            .unwrap();
        control.next_request().await;
        for _ in 0..64 {
            control.send_text("chunk");
        }
        control.finish();
        let State::Active { completion, .. } = &inputs.state else {
            panic!("missing step")
        };
        while !completion.is_closed() {
            tokio::task::yield_now().await;
        }
        assert_eq!(completion.len(), 1);
        inputs.finish().await.unwrap();
        inputs.shutdown().await;
    });
}

#[test]
fn duplicate_or_foreign_completion_invalidates_the_step() {
    let done = AgentEvent::CompletionFinished { usage: None };
    for foreign in [false, true] {
        let (signal, completion) = mpsc::channel(1);
        let observer = Completion {
            root: "root".into(),
            signal,
            invalid: false.into(),
        };
        observer.on_event(&observer.root, &done);
        assert!(!observer.invalid.get());
        let id: ThreadId = if foreign { "child" } else { "root" }.into();
        observer.on_event(&id, &done);
        assert!(observer.invalid.get());
        assert_eq!(completion.len(), 1);
    }
}

#[test]
fn rejected_tool_cannot_schedule_a_fallback_round() {
    run(async {
        let (model, mut control) = model();
        let id: ThreadId = "root".into();
        let tool = Double::default();
        let mut inputs = RootInputs::new(
            id.clone(),
            InMemoryConversationStore::new(),
            InMemoryStateStore::new(),
            model,
            Some(tool.clone()),
        );
        let input = || (InputMessage::user_text(id.clone(), "double 21"), "key");
        inputs.submit(input(), None, || {}).await.unwrap();
        control.next_request().await;
        // No grant was issued. Infinity tries to enqueue its generic error result.
        control.send_tool_call(CALL, ACTION, json!({"value": 21}));
        control.finish();
        assert_eq!(inputs.finish().await, Err(Rejection::Closed));
        assert!(tool.grant.lock().unwrap().receipt.is_none());
        assert!(control.try_next_request().is_none());
        assert_eq!(
            inputs.submit(input(), None, || panic!("retry")).await,
            Err(Rejection::Closed)
        );
    });
}

#[test]
fn stalled_step_expires_or_can_be_shut_down_early() {
    run(async {
        for cancel in [true, false] {
            let (model, mut control) = model();
            let (id, mut inputs) = fixture(model);
            inputs
                .submit((InputMessage::user_text(id, "wait"), "key"), None, || {})
                .await
                .unwrap();
            control.next_request().await;
            if cancel {
                inputs.shutdown().await;
            }
            assert_eq!(inputs.finish().await, Err(Rejection::Closed));
            assert!(inputs.is_closed());
            assert!(control.try_next_request().is_none());
        }
    });
}

#[test]
fn failed_provider_cannot_reopen_admission() {
    for class in [
        ErrorClass::Fatal,
        ErrorClass::Transient,
        ErrorClass::Throttled,
    ] {
        run(async {
            let (model, mut control) = model();
            let (id, mut inputs) = fixture(model);
            let input = || (InputMessage::user_text(id.clone(), "wait"), "key");
            inputs.submit(input(), None, || {}).await.unwrap();
            control.next_request().await;
            control.send_error(CompletionError::provider(class, "synthetic failure"));
            control.drop_stream();
            assert_eq!(inputs.finish().await, Err(Rejection::Closed));
            assert_eq!(
                inputs.submit(input(), None, || panic!("retry")).await,
                Err(Rejection::Closed)
            );
            assert!(control.try_next_request().is_none());
        });
    }
}

#[test]
fn tool_result_overflow_cannot_retry_with_a_placeholder() {
    run(async {
        let (model, mut control) = model();
        let id: ThreadId = "root".into();
        let tool = Double::default();
        tool.grant.lock().unwrap().thread = Some(id.clone());
        let mut inputs = RootInputs::new(
            id.clone(),
            InMemoryConversationStore::new(),
            InMemoryStateStore::new(),
            model,
            Some(tool.clone()),
        );
        inputs
            .submit(
                (InputMessage::user_text(id.clone(), "double 21"), "key"),
                None,
                || {},
            )
            .await
            .unwrap();
        control.next_request().await;
        control.send_tool_call(CALL, ACTION, json!({"value": 21}));
        control.finish();
        inputs.finish().await.unwrap();
        assert_eq!(tool.grant.lock().unwrap().receipt, Some((CALL.into(), 42)));
        let mut result = InputMessage::user_text(id, "");
        result.content = InputMessageContent::User(UserContent::ToolResult(ToolResult {
            id: CALL.into(),
            call_id: None,
            content: vec![ToolResultContent::text("42")],
        }));
        inputs
            .submit((result, "result"), None, || {})
            .await
            .unwrap();
        control.next_request().await;
        control.send_error(CompletionError::provider(
            ErrorClass::ContextOverflow,
            "synthetic overflow",
        ));
        control.drop_stream();
        assert_eq!(inputs.finish().await, Err(Rejection::Closed));
        assert!(
            control.try_next_request().is_none(),
            "unexpected placeholder retry"
        );
    });
}

async fn invoke(model: &ResolvedModel, id: &str) -> bool {
    model
        .provider
        .invoke_model(id, CompletionRequest::default())
        .await
        .is_ok()
}

#[test]
fn model_resolution_cannot_replenish_a_step() {
    run(async {
        let (model, mut control) = model();
        let root: ThreadId = "root".into();
        let source = StepModel {
            model,
            root: root.clone(),
            slot: CallSlot::default(),
        };
        let _step = source.slot.open();
        let first = source.resolve(&root).await.unwrap();
        let other = source.resolve(&root).await.unwrap();
        assert!(invoke(&first, &first.model_id).await);
        assert!(control.try_next_request().is_some());
        assert!(!invoke(&other, &other.model_id).await);
        assert!(control.try_next_request().is_none());
    });
}

#[test]
fn model_mismatch_consumes_the_step_without_dispatch() {
    run(async {
        let (model, mut control) = model();
        let root: ThreadId = "root".into();
        let source = StepModel {
            model,
            root: root.clone(),
            slot: CallSlot::default(),
        };
        let _step = source.slot.open();
        let resolved = source.resolve(&root).await.unwrap();
        assert!(!invoke(&resolved, "other").await);
        assert!(!invoke(&resolved, &resolved.model_id).await);
        assert!(control.try_next_request().is_none());
    });
}

#[test]
fn stale_provider_and_foreign_root_cannot_use_new_admission() {
    run(async {
        let (model, mut control) = model();
        let root: ThreadId = "root".into();
        let source = StepModel {
            model,
            root: root.clone(),
            slot: CallSlot::default(),
        };
        assert!(source.resolve(&root).await.is_err());
        let first = source.slot.open();
        let stale = source.resolve(&root).await.unwrap();
        drop(first);
        let second = source.slot.open();
        assert!(!invoke(&stale, &stale.model_id).await);
        let fresh = source.resolve(&root).await.unwrap();
        assert!(invoke(&fresh, &fresh.model_id).await);
        assert!(control.try_next_request().is_some());
        drop(second);
        let _third = source.slot.open();
        let current = source.resolve(&root).await.unwrap();
        assert!(source.resolve(&ThreadId::from("other")).await.is_err());
        assert!(!invoke(&current, &current.model_id).await);
        assert!(control.try_next_request().is_none());
    });
}
