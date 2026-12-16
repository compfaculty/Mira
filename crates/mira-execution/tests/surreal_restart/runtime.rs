use super::*;
use runtime::{ApprovedTool, ToolAdapter, ToolOutcome};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::{Notify, oneshot};

struct Double {
    checks: AtomicUsize,
    started: Arc<Notify>,
    effects: Arc<AtomicUsize>,
}

impl ApprovedTool for Double {
    type Input = u8;
    type Output = u16;

    fn key(&self) -> JobKey {
        JobKey::new(JobName::new("double").unwrap(), 1).unwrap()
    }

    fn decode(&self, bytes: &[u8]) -> Result<u8, JobError> {
        match bytes {
            [byte] => Ok(*byte),
            _ => Err(JobError::InvalidState),
        }
    }

    fn permitted(&self, run: &AgentRun, _: &AgentTurn, input: &u8) -> bool {
        // Simulate a grant withdrawn between the transaction and execution.
        let current =
            run.scope()[2] != "withdrawn" || self.checks.fetch_add(1, Ordering::SeqCst) == 0;
        current && run.scope()[1] == "operator" && *input <= 21
    }

    async fn execute(&self, _: &AgentRun, _: &EnqueueKey, input: &u8) -> Result<u16, JobError> {
        if *input == 0 {
            self.started.notify_one();
            std::future::pending::<()>().await;
        }
        if *input == 1 {
            return Ok(3); // Invalid destination result.
        }
        self.effects.fetch_add(1, Ordering::SeqCst);
        Ok(2 * u16::from(*input))
    }

    fn receipt(&self, input: &u8, output: &u16) -> Result<Vec<u8>, JobError> {
        if *output != 2 * u16::from(*input) {
            return Err(JobError::IdempotencyConflict);
        }
        Ok(output.to_be_bytes().to_vec())
    }
}

pub(super) async fn exercise(store: &SurrealTurnStore) {
    let effects = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(Notify::new());
    let register = |limit| {
        ToolAdapter::new(
            Double {
                checks: AtomicUsize::new(0),
                started: started.clone(),
                effects: effects.clone(),
            },
            1,
            limit,
        )
    };
    assert!(matches!(
        register(Duration::ZERO),
        Err(JobError::InvalidPolicy)
    ));
    let adapter = register(TIMEOUT).unwrap();
    let nonce = EnqueueKey::new("decision").unwrap();
    let expires = SystemTime::now() + Duration::from_secs(60);
    for (id, bytes, expected) in [
        ("malformed", vec![21, 21], Err(JobError::InvalidState)),
        ("version", vec![21], Err(JobError::InvalidPolicy)),
        ("denied", vec![22], Ok(ToolOutcome::Revoked)),
        ("cancelled", vec![21], Ok(ToolOutcome::Revoked)),
        ("lost", vec![21], Ok(ToolOutcome::Revoked)),
        ("withdrawn", vec![21], Ok(ToolOutcome::Interrupted)),
        ("bad-receipt", vec![1], Err(JobError::IdempotencyConflict)),
        ("timeout", vec![0], Ok(ToolOutcome::TimedOut)),
    ] {
        let run = AgentRun::new("tenant", "operator", id).unwrap();
        let mut action = turn("input", 1);
        action.arguments = bytes;
        if id == "version" {
            action.tool = JobKey::new(JobName::new("double").unwrap(), 2).unwrap();
        }
        let key = &action.input_key;
        store.reserve_for_approval(&run, &action).await.unwrap();
        let grant = Approval {
            run: &run,
            turn: &action,
            nonce: &nonce,
            expires,
        };
        let (tx, rx) = oneshot::channel();
        match id {
            "cancelled" => tx.send(()).unwrap(),
            "lost" => drop(tx),
            _ => {}
        }
        let bounded = register(Duration::from_millis(5)).unwrap();
        assert_eq!(
            bounded.invoke(store, &run, key, &grant, rx).await,
            expected,
            "{id}"
        );
        let saved = store.get(&run, key).await.unwrap().unwrap();
        match expected {
            Ok(ToolOutcome::Revoked) => {
                assert!(saved.state == ActionState::Revoked);
                store.cancel_pending(&run, key).await.unwrap();
            }
            Ok(ToolOutcome::TimedOut | ToolOutcome::Interrupted)
            | Err(JobError::IdempotencyConflict) => assert!(saved.state == ActionState::Dispatched),
            _ => assert!(saved.state == ActionState::Pending),
        }
    }
    assert_eq!(effects.load(Ordering::SeqCst), 0);

    let run = AgentRun::new("tenant", "operator", "active").unwrap();
    let blocked = AgentTurn {
        arguments: vec![0],
        ..turn("blocked", 1)
    };
    store.reserve_for_approval(&run, &blocked).await.unwrap();
    let approval = Approval {
        run: &run,
        turn: &blocked,
        nonce: &nonce,
        expires,
    };
    let other = AgentRun::new("tenant", "operator", "other").unwrap();
    let valid = turn("ok", 1);
    store.reserve_for_approval(&other, &valid).await.unwrap();
    let grant = Approval {
        run: &other,
        turn: &valid,
        nonce: &nonce,
        expires,
    };
    let changed = AgentTurn {
        arguments: vec![19],
        ..turn("ok", 1)
    };
    let (cancel, signal) = oneshot::channel();
    drop(cancel);
    assert_eq!(
        adapter
            .invoke(
                store,
                &other,
                &valid.input_key,
                &Approval {
                    turn: &changed,
                    ..grant
                },
                signal
            )
            .await,
        Err(JobError::InvalidState)
    );
    let (tx, rx) = oneshot::channel();
    // Consume the timeout fixture's notification before testing backpressure.
    timeout(TIMEOUT, started.notified()).await.unwrap();
    let (result, ()) = tokio::join!(
        adapter.invoke(store, &run, &blocked.input_key, &approval, rx),
        async {
            timeout(TIMEOUT, started.notified()).await.unwrap();
            let (_keep, rx) = oneshot::channel();
            assert_eq!(
                adapter
                    .invoke(store, &other, &valid.input_key, &grant, rx)
                    .await,
                Err(JobError::WorkerBusy)
            );
            let (cancel, rx) = oneshot::channel();
            drop(cancel);
            assert_eq!(
                adapter
                    .invoke(store, &other, &valid.input_key, &grant, rx)
                    .await,
                Err(JobError::WorkerBusy)
            );
            tx.send(()).unwrap();
        }
    );
    assert_eq!(result, Ok(ToolOutcome::Interrupted));
    assert!(store.latest(&run).await.unwrap().unwrap().state == ActionState::Dispatched);
    let (_keep, rx) = oneshot::channel();
    assert_eq!(
        adapter
            .invoke(store, &other, &valid.input_key, &grant, rx)
            .await,
        Ok(ToolOutcome::Completed(42))
    );
    assert!(
        store.latest(&other).await.unwrap().unwrap().state == ActionState::Completed(vec![0, 42])
    );
    let (_keep, rx) = oneshot::channel();
    assert_eq!(
        adapter
            .invoke(store, &other, &valid.input_key, &grant, rx)
            .await,
        Err(JobError::InvalidState)
    );
    assert_eq!(effects.load(Ordering::SeqCst), 1);
}
