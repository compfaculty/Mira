use super::*;
use Deduplication::{Existing, Inserted};
use std::time::SystemTime;

const LIMITS: RunLimits = RunLimits {
    tokens: 16,
    credits: 10,
    calls: 2,
};
const USAGE: Usage = Usage {
    input_tokens: 4,
    output_tokens: 2,
    credits: 3,
};

fn request(key: &str) -> ProviderCall {
    ProviderCall {
        key: EnqueueKey::new(key).unwrap(),
        profile: EnqueueKey::new("synthetic-v1").unwrap(),
        input_tokens: 4,
        output_cap: 6,
        credit_cap: 7,
    }
}

fn one_insert(
    results: (
        Result<Deduplication<()>, JobError>,
        Result<Deduplication<()>, JobError>,
    ),
) {
    assert!(
        matches!(
            results,
            (Ok(Inserted(())), Ok(Existing(()))) | (Ok(Existing(())), Ok(Inserted(())))
        ),
        "{results:?}"
    );
}

#[tokio::test]
#[ignore = "requires the approved SurrealDB binary and an isolated loopback environment"]
async fn live_policy_recovery() {
    let _fixture = FIXTURE_LOCK.lock().await;
    let binary = std::env::var_os("MIRA_EXECUTION_SURREAL_BINARY").unwrap();
    let mut server = Server::new(Path::new(&binary)).await;
    let owner = server.owner().await;
    owner
        .query("DEFINE USER worker ON DATABASE PASSWORD 'synthetic-execution-worker' ROLES EDITOR")
        .await
        .unwrap()
        .check()
        .unwrap();
    for schema in [
        AGENT_SCHEMA_V1,
        AGENT_POLICY_SCHEMA_V1,
        AGENT_POLICY_SCHEMA_V1,
    ] {
        owner.query(schema).await.unwrap().check().unwrap();
    }
    let run = AgentRun::new("tenant", "principal", "run").unwrap();
    let store = connect(&server).await;
    let first = request("first");
    let next = request("next");
    let key = &first.key;
    owner.query("DEFINE EVENT reject_call ON mira_agent_call WHEN $event = 'CREATE' THEN { THROW 'injected'; }").await.unwrap().check().unwrap();
    assert_eq!(
        store.reserve_call(&run, LIMITS, &first).await,
        Err(JobError::StoreUnavailable)
    );
    assert!(store.remaining(&run).await.unwrap().is_none());
    owner
        .query("REMOVE EVENT reject_call ON mira_agent_call")
        .await
        .unwrap()
        .check()
        .unwrap();
    let other = connect(&server).await;
    one_insert(tokio::join!(
        store.reserve_call(&run, LIMITS, &first),
        other.reserve_call(&run, LIMITS, &first)
    ));
    drop((owner, store, other));

    // Lose the reservation acknowledgement, then try both delivery identities.
    let store = restart(&mut server).await;
    assert_eq!(
        store.reserve_call(&run, LIMITS, &first).await,
        Ok(Existing(()))
    );
    assert_eq!(
        store.reserve_call(&run, LIMITS, &next).await,
        Err(JobError::InvalidState)
    );
    assert_eq!(
        store
            .reserve_call(
                &run,
                RunLimits {
                    tokens: 100,
                    ..LIMITS
                },
                &first
            )
            .await,
        Err(JobError::InvalidPolicy)
    );
    assert_eq!(
        store
            .reserve_call(
                &run,
                LIMITS,
                &ProviderCall {
                    output_cap: 7,
                    ..request("first")
                }
            )
            .await,
        Err(JobError::IdempotencyConflict)
    );
    for bad in [
        Usage {
            credits: 0,
            ..USAGE
        },
        Usage {
            input_tokens: 3,
            ..USAGE
        },
        Usage {
            output_tokens: 0,
            ..USAGE
        },
        Usage {
            output_tokens: 7,
            ..USAGE
        },
        Usage {
            credits: 8,
            ..USAGE
        },
    ] {
        assert_eq!(
            store.settle_call(&run, key, bad).await,
            Err(JobError::InvalidPolicy)
        );
    }
    // Fail after the refund write. Both halves of settlement must roll back.
    let owner = server.owner().await;
    owner.query("DEFINE EVENT reject_usage ON mira_agent_call WHEN $event = 'UPDATE' THEN { THROW 'injected'; }").await.unwrap().check().unwrap();
    assert_eq!(
        store.settle_call(&run, key, USAGE).await,
        Err(JobError::StoreUnavailable)
    );
    owner
        .query("REMOVE EVENT reject_usage ON mira_agent_call")
        .await
        .unwrap()
        .check()
        .unwrap();
    drop(owner);
    let left = store.remaining(&run).await.unwrap().unwrap();
    assert_eq!((left.tokens, left.credits, left.calls), (6, 3, 1));
    assert!(left.pending.as_ref() == Some(key));
    let other = connect(&server).await;
    one_insert(tokio::join!(
        store.settle_call(&run, key, USAGE),
        other.settle_call(&run, key, USAGE)
    ));
    drop((store, other));
    let store = restart(&mut server).await;
    assert_eq!(store.settle_call(&run, key, USAGE).await, Ok(Existing(())));
    assert_eq!(
        store
            .settle_call(
                &run,
                key,
                Usage {
                    credits: 4,
                    ..USAGE
                }
            )
            .await,
        Err(JobError::IdempotencyConflict)
    );
    let left = store.remaining(&run).await.unwrap().unwrap();
    assert_eq!((left.tokens, left.credits, left.calls), (10, 7, 1));
    assert!(left.pending.is_none());
    for excessive in [
        ProviderCall {
            output_cap: 7,
            ..request("next")
        },
        ProviderCall {
            credit_cap: 8,
            ..request("next")
        },
    ] {
        assert_eq!(
            store.reserve_call(&run, LIMITS, &excessive).await,
            Err(JobError::LimitExceeded)
        );
    }
    assert_eq!(
        store.reserve_call(&run, LIMITS, &next).await,
        Ok(Inserted(()))
    );
    assert_eq!(
        store.settle_call(&run, &next.key, USAGE).await,
        Ok(Inserted(()))
    );
    assert_eq!(
        store
            .reserve_call(
                &run,
                LIMITS,
                &ProviderCall {
                    input_tokens: 1,
                    output_cap: 1,
                    credit_cap: 1,
                    ..request("third")
                }
            )
            .await,
        Err(JobError::LimitExceeded)
    );
    // Verify existing accounting works before upgrading the live database.
    let owner = server.owner().await;
    for _ in 0..2 {
        owner
            .query(AGENT_RESPONSE_SCHEMA_V1)
            .await
            .unwrap()
            .check()
            .unwrap();
    }
    drop(owner);
    assert!(matches!(
        store.recover_response(&run, &first, b"request").await,
        Err(JobError::IdempotencyConflict)
    ));
    assert_eq!(
        store
            .settle_response(&run, &first, b"request", USAGE, b"retroactive")
            .await,
        Err(JobError::IdempotencyConflict)
    );
    drop(store);
    responses(&mut server).await;
    reconciliation::exercise(&server).await;
    approvals(&mut server, &run).await;
    runtime_tests::exercise(&connect(&server).await).await;
}

async fn approvals(server: &mut Server, run: &AgentRun) {
    let store = connect(server).await;
    let first = turn("input", 1);
    let key = &first.input_key;
    let nonce = EnqueueKey::new("decision").unwrap();
    let grant = Approval {
        run,
        turn: &first,
        nonce: &nonce,
        expires: SystemTime::now() + Duration::from_secs(300),
    };
    store.reserve_for_approval(run, &first).await.unwrap();
    drop(store);
    let store = restart(server).await;
    assert_eq!(
        store.reserve(run, &first).await,
        Err(JobError::IdempotencyConflict)
    );
    assert!(store.dispatch(run, key, |_, _| true).await.is_err());
    for wrong in [
        AgentRun::new("other", "principal", "run").unwrap(),
        AgentRun::new("tenant", "other", "run").unwrap(),
        AgentRun::new("tenant", "principal", "other").unwrap(),
    ] {
        assert!(store.remaining(&wrong).await.unwrap().is_none());
        assert!(matches!(
            store
                .dispatch_approved(
                    run,
                    key,
                    &Approval {
                        run: &wrong,
                        ..grant
                    },
                    |_, _| true
                )
                .await,
            Err(JobError::InvalidPolicy)
        ));
    }
    let changed = AgentTurn {
        arguments: vec![22],
        ..turn("input", 1)
    };
    let version = AgentTurn {
        tool: JobKey::new(JobName::new("double").unwrap(), 2).unwrap(),
        ..turn("input", 1)
    };
    for invalid in [
        Approval {
            turn: &changed,
            ..grant
        },
        Approval {
            turn: &version,
            ..grant
        },
        Approval {
            expires: SystemTime::UNIX_EPOCH,
            ..grant
        },
    ] {
        assert!(matches!(
            store
                .dispatch_approved(run, key, &invalid, |_, _| true)
                .await,
            Err(JobError::InvalidState)
        ));
    }
    let other = connect(server).await;
    let (a, b) = tokio::join!(
        store.dispatch_approved(run, key, &grant, |_, _| true),
        other.dispatch_approved(run, key, &grant, |_, _| true)
    );
    assert!(matches!(
        (a, b),
        (
            Ok(Some(_)),
            Err(JobError::InvalidState | JobError::IdempotencyConflict)
        ) | (
            Err(JobError::InvalidState | JobError::IdempotencyConflict),
            Ok(Some(_))
        )
    ));
    drop((store, other));
    let store = restart(server).await;
    assert!(
        store
            .dispatch_approved(run, key, &grant, |_, _| true)
            .await
            .is_err()
    );
    store.complete(run, key, b"done").await.unwrap();
    let second = turn("next", 2);
    store.reserve_for_approval(run, &second).await.unwrap();
    let replay = Approval {
        turn: &second,
        ..grant
    };
    assert!(matches!(
        store
            .dispatch_approved(run, &second.input_key, &replay, |_, _| true)
            .await,
        Err(JobError::IdempotencyConflict)
    ));
    let fresh = EnqueueKey::new("fresh").unwrap();
    assert!(
        store
            .dispatch_approved(
                run,
                &second.input_key,
                &Approval {
                    nonce: &fresh,
                    ..replay
                },
                |_, _| false
            )
            .await
            .unwrap()
            .is_none()
    );
    assert!(store.latest(run).await.unwrap().unwrap().state == ActionState::Revoked);
}

#[path = "runtime.rs"]
mod runtime_tests;

async fn responses(server: &mut Server) {
    let store = connect(server).await;
    let run = AgentRun::new("tenant", "operator", "response").unwrap();
    let call = request("round");
    let binding = b"request";
    let bytes = b"validated response";
    assert_eq!(
        store.reserve_request(&run, LIMITS, &call, binding).await,
        Ok(Inserted(()))
    );
    let held = store.remaining(&run).await.unwrap().unwrap();
    assert_eq!(
        store.reserve_request(&run, LIMITS, &call, b"changed").await,
        Err(JobError::IdempotencyConflict)
    );
    assert_eq!(
        store
            .settle_response(&run, &call, b"changed", USAGE, bytes)
            .await,
        Err(JobError::IdempotencyConflict)
    );
    assert_eq!(
        store.settle_call(&run, &call.key, USAGE).await,
        Err(JobError::IdempotencyConflict)
    );
    assert!(store.remaining(&run).await.unwrap().as_ref() == Some(&held));
    let owner = server.owner().await;
    // A failed final write must restore both the call and the budget.
    owner.query("DEFINE EVENT reject_response ON mira_agent_response WHEN $event = 'CREATE' THEN { THROW 'injected'; }")
        .await.unwrap().check().unwrap();
    assert_eq!(
        store
            .settle_response(&run, &call, binding, USAGE, bytes)
            .await,
        Err(JobError::StoreUnavailable)
    );
    assert!(store.remaining(&run).await.unwrap().as_ref() == Some(&held));
    assert!(matches!(
        store.recover_response(&run, &call, binding).await,
        Err(JobError::InvalidState)
    ));
    owner
        .query("REMOVE EVENT reject_response ON mira_agent_response")
        .await
        .unwrap()
        .check()
        .unwrap();
    drop(owner);
    let other = connect(server).await;
    one_insert(tokio::join!(
        store.settle_response(&run, &call, binding, USAGE, bytes),
        other.settle_response(&run, &call, binding, USAGE, bytes),
    ));
    drop((store, other));

    let store = restart(server).await;
    let saved = store.recover_response(&run, &call, binding).await.unwrap();
    assert_eq!(saved.bytes, bytes);
    assert_eq!(saved.usage, USAGE);
    assert_eq!(
        store
            .settle_response(&run, &call, binding, USAGE, bytes)
            .await,
        Ok(Existing(()))
    );
    assert_eq!(
        store
            .settle_response(&run, &call, binding, USAGE, b"changed")
            .await,
        Err(JobError::IdempotencyConflict)
    );
    assert_eq!(
        store
            .settle_response(&run, &call, b"changed", USAGE, bytes)
            .await,
        Err(JobError::IdempotencyConflict)
    );
    assert!(matches!(
        store.recover_response(&run, &call, b"changed").await,
        Err(JobError::IdempotencyConflict)
    ));
    let changed = ProviderCall {
        profile: EnqueueKey::new("other").unwrap(),
        ..request("round")
    };
    assert!(matches!(
        store.recover_response(&run, &changed, binding).await,
        Err(JobError::IdempotencyConflict)
    ));
    for wrong in [
        AgentRun::new("other", "operator", "response").unwrap(),
        AgentRun::new("tenant", "other", "response").unwrap(),
        AgentRun::new("tenant", "operator", "other").unwrap(),
    ] {
        assert!(matches!(
            store.recover_response(&wrong, &call, binding).await,
            Err(JobError::NotFound)
        ));
    }
    let left = store.remaining(&run).await.unwrap().unwrap();
    assert!(left.pending.is_none());
    assert_eq!((left.tokens, left.credits, left.calls), (10, 7, 1));
}

#[path = "reconciliation.rs"]
mod reconciliation;
