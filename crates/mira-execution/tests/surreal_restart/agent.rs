use super::*;
use mira_execution::surreal::agent::*;

fn turn(input: &str, revision: u32) -> AgentTurn {
    AgentTurn {
        input_key: EnqueueKey::new(input).unwrap(),
        revision,
        payload: b"double 21".to_vec(),
        history: format!("processed={input};call=double").into_bytes(),
        tool: JobKey::new(JobName::new("double").unwrap(), 1).unwrap(),
        arguments: vec![21],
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

#[tokio::test]
#[ignore = "requires the approved SurrealDB binary and an isolated loopback environment"]
async fn live_agent_turn_recovery() {
    use Deduplication::{Existing, Inserted};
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
        JOB_SCHEMA_V1,
        WORKFLOW_SCHEMA_V1,
        AGENT_SCHEMA_V1,
        AGENT_SCHEMA_V1,
    ] {
        owner.query(schema).await.unwrap().check().unwrap();
    }
    let run = AgentRun::new("tenant", "principal", "run").unwrap();
    let first = turn("input-1", 1);
    let key = &first.input_key;
    let second = turn("input-2", 2);
    let store = connect(&server).await;
    assert_eq!(
        store.reserve(&run, &second).await,
        Err(JobError::InvalidState)
    );

    // Fail the insert after writing the head. Neither record may survive.
    owner.query("DEFINE EVENT reject_turn ON mira_agent_turn WHEN $event = 'CREATE' THEN { THROW 'injected'; }").await.unwrap().check().unwrap();
    assert_eq!(
        store.reserve(&run, &first).await,
        Err(JobError::StoreUnavailable)
    );
    assert!(store.latest(&run).await.unwrap().is_none());
    assert!(store.get(&run, key).await.unwrap().is_none());
    owner
        .query("REMOVE EVENT reject_turn ON mira_agent_turn")
        .await
        .unwrap()
        .check()
        .unwrap();
    drop(owner);

    let other = connect(&server).await;
    let (a, b) = tokio::join!(store.reserve(&run, &first), other.reserve(&run, &first));
    assert!(
        matches!(
            (a, b),
            (Ok(Inserted(())), Ok(Existing(()))) | (Ok(Existing(())), Ok(Inserted(())))
        ),
        "{a:?}, {b:?}"
    );
    drop((store, other));
    let store = restart(&mut server).await;
    // Simulate a client that never observed the first commit acknowledgement.
    assert_eq!(store.reserve(&run, &first).await, Ok(Existing(())));
    let restored = store.latest(&run).await.unwrap().unwrap();
    assert!(restored.turn == first && restored.state == ActionState::Pending);
    for wrong in [
        AgentRun::new("other", "principal", "run").unwrap(),
        AgentRun::new("tenant", "other", "run").unwrap(),
        AgentRun::new("tenant", "principal", "other").unwrap(),
    ] {
        assert!(store.get(&wrong, key).await.unwrap().is_none());
        assert!(matches!(
            store.dispatch(&wrong, key, |_, _| true).await,
            Err(JobError::NotFound)
        ));
    }
    let mut changed = turn("input-1", 1);
    changed.payload.push(0);
    assert_eq!(
        store.reserve(&run, &changed).await,
        Err(JobError::IdempotencyConflict)
    );
    let mut changed = turn("input-1", 1);
    changed.arguments[0] = 22;
    assert_eq!(
        store.reserve(&run, &changed).await,
        Err(JobError::IdempotencyConflict)
    );
    assert_eq!(
        store.reserve(&run, &second).await,
        Err(JobError::InvalidState)
    );
    assert_eq!(
        store.complete(&run, key, b"42").await,
        Err(JobError::InvalidState)
    );

    let other = connect(&server).await;
    let allowed =
        |scope: &AgentRun, action: &AgentTurn| scope.scope() == run.scope() && *action == first;
    let (a, b) = tokio::join!(
        store.dispatch(&run, key, allowed),
        other.dispatch(&run, key, allowed)
    );
    let dispatched = match (a, b) {
        (Ok(Some(action)), Err(JobError::InvalidState))
        | (Err(JobError::InvalidState), Ok(Some(action))) => action,
        _ => panic!("expected exactly one dispatch"),
    };
    assert!(dispatched == first);
    drop((store, other));
    let store = restart(&mut server).await;
    assert!(store.latest(&run).await.unwrap().unwrap().state == ActionState::Dispatched);
    assert!(matches!(
        store.dispatch(&run, key, allowed).await,
        Err(JobError::InvalidState)
    ));
    assert_eq!(
        store.reserve(&run, &second).await,
        Err(JobError::InvalidState)
    );
    assert_eq!(store.complete(&run, key, b"42").await, Ok(Inserted(())));
    assert_eq!(
        store.complete(&run, key, b"43").await,
        Err(JobError::IdempotencyConflict)
    );

    assert_eq!(store.reserve(&run, &second).await, Ok(Inserted(())));
    drop(store);
    let store = restart(&mut server).await;
    assert_eq!(store.complete(&run, key, b"42").await, Ok(Existing(())));
    assert_eq!(store.reserve(&run, &first).await, Ok(Existing(())));
    assert!(
        store.get(&run, key).await.unwrap().unwrap().state
            == ActionState::Completed(b"42".to_vec())
    );
    // A grant revoked during downtime is rechecked against the stored action.
    assert!(
        store
            .dispatch(&run, &second.input_key, |_, _| false)
            .await
            .unwrap()
            .is_none()
    );
    drop(store);
    let store = restart(&mut server).await;
    let latest = store.latest(&run).await.unwrap().unwrap();
    assert!(latest.turn == second && latest.state == ActionState::Revoked);
    assert!(matches!(
        store.dispatch(&run, &second.input_key, |_, _| true).await,
        Err(JobError::InvalidState)
    ));
    assert_eq!(
        store.complete(&run, &second.input_key, b"42").await,
        Err(JobError::InvalidState)
    );

    // Distinct deliveries must contend on the same head even with disjoint IDs.
    let other = connect(&server).await;
    let left = turn("left", 3);
    let right = turn("right", 3);
    let (a, b) = tokio::join!(store.reserve(&run, &left), other.reserve(&run, &right));
    let (winner, loser) = match (a, b) {
        (Ok(Inserted(())), Err(JobError::InvalidState)) => (left, right),
        (Err(JobError::InvalidState), Ok(Inserted(()))) => (right, left),
        _ => panic!("expected one turn at revision 3, got {a:?}, {b:?}"),
    };
    assert!(store.latest(&run).await.unwrap().unwrap().turn == winner);
    assert!(other.get(&run, &loser.input_key).await.unwrap().is_none());
}

#[path = "policy.rs"]
mod policy;
