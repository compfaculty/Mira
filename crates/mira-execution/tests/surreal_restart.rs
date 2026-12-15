#![cfg(feature = "surrealdb")]

#[path = "surreal_restart/agent.rs"]
mod agent_tests;
#[path = "surreal_restart/workflow.rs"]
mod workflow_tests;

use mira_execution::{surreal::*, *};
use std::future::pending;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use surrealdb::{
    Surreal,
    engine::remote::ws::Client,
    types::{Array, RecordId},
};
use tokio::{
    sync::{Barrier, Semaphore, mpsc},
    time::{sleep, timeout},
};

#[path = "support/server.rs"]
mod server;
use server::{Server, TIMEOUT};

// Server startup releases the ephemeral port before the child can bind it.
static FIXTURE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Server {
    async fn worker(&self) -> Arc<SurrealJobStore> {
        Arc::new(SurrealJobStore::new(&self.runtime().await, TIMEOUT).unwrap())
    }
}

fn key(version: u32) -> JobKey {
    JobKey::new(JobName::new("fixture.execution").unwrap(), version).unwrap()
}

fn definition(version: u32) -> JobDefinition {
    JobDefinition::new(
        key(version),
        16,
        RetryPolicy::new(
            2,
            Duration::from_millis(40),
            Duration::from_millis(100),
            Duration::ZERO,
            u64::MAX,
        )
        .unwrap(),
        LeasePolicy::new(
            Duration::from_secs(if version == 1 { 2 } else { 10 }),
            Duration::from_millis(400),
            Duration::from_secs(if version == 1 { 4 } else { 20 }),
        )
        .unwrap(),
    )
    .unwrap()
}

fn new_job(registry: &JobRegistry, version: u32, bytes: &[u8], enqueue_key: &str) -> NewJob {
    NewJob::new(
        registry,
        &key(version),
        bytes.to_vec(),
        Some(EnqueueKey::new(enqueue_key).unwrap()),
    )
    .unwrap()
}

fn effect(key: &str) -> OutboxEffect {
    OutboxEffect::new(EffectIdempotencyKey::new(key).unwrap(), vec![0x00, 0xff]).unwrap()
}

struct RecoveringJob {
    store: Arc<SurrealJobStore>,
    entered: mpsc::Sender<AttemptFence>,
    finish: Arc<Semaphore>,
}

impl Job for RecoveringJob {
    type Input = u8;

    fn decode(&self, payload: &[u8]) -> Result<u8, InvalidPayload> {
        let [input] = payload else {
            return Err(InvalidPayload);
        };
        Ok(*input)
    }

    async fn run(&self, context: JobContext, input: u8) -> Result<(), HandlerError> {
        assert_eq!(input, 7);
        let fence = context.fence();
        let staged = self.store.stage_effect(fence, effect("recover")).await;
        if fence.attempt == 1 {
            assert_eq!(staged, Ok(Deduplication::Inserted(())));
            self.entered.send(fence).await.unwrap();
            pending().await
        } else {
            assert_eq!(staged, Ok(Deduplication::Existing(())));
            self.entered.send(fence).await.unwrap();
            self.finish.acquire().await.unwrap().forget();
            Ok(())
        }
    }
}

fn registry(
    store: &Arc<SurrealJobStore>,
    entered: mpsc::Sender<AttemptFence>,
    finish: &Arc<Semaphore>,
) -> Arc<JobRegistry> {
    let mut registry = JobRegistry::default();
    for version in [1, 2] {
        registry
            .register(
                definition(version),
                RecoveringJob {
                    store: store.clone(),
                    entered: entered.clone(),
                    finish: finish.clone(),
                },
            )
            .unwrap();
    }
    Arc::new(registry)
}

struct Operator;

impl RedrivePolicy for Operator {
    fn permits(&self, _: &FailedJob, request: &RedriveRequest) -> bool {
        request.actor() == "fixture-operator"
    }
}

async fn count(db: &Surreal<Client>, table: &str) -> u64 {
    let mut response = db
        .query("RETURN array::len(SELECT VALUE id FROM type::table($table))")
        .bind(("table", table))
        .await
        .unwrap()
        .check()
        .unwrap();
    response.take::<Option<u64>>(0).unwrap().unwrap()
}

#[tokio::test]
#[ignore = "requires the approved SurrealDB binary and an isolated loopback environment"]
async fn live_database_restart_and_transactional_contract() {
    let _fixture = FIXTURE_LOCK.lock().await;
    let binary = std::env::var_os("MIRA_EXECUTION_SURREAL_BINARY")
        .expect("set MIRA_EXECUTION_SURREAL_BINARY");
    let mut server = Server::new(Path::new(&binary)).await;
    let owner = server.owner().await;
    owner
        .query("DEFINE USER worker ON DATABASE PASSWORD 'synthetic-execution-worker' ROLES EDITOR")
        .await
        .unwrap()
        .check()
        .unwrap();
    for _ in 0..2 {
        owner.query(JOB_SCHEMA_V1).await.unwrap().check().unwrap();
    }
    let store = server.worker().await;
    let (entered, mut attempts) = mpsc::channel(4);
    let finish = Arc::new(Semaphore::new(0));
    let jobs = registry(&store, entered.clone(), &finish);
    let a = new_job(&jobs, 1, &[7], "restart");
    let b = new_job(&jobs, 1, &[7], "restart");
    let (a, b) = tokio::join!(store.enqueue(a), store.enqueue(b));
    let job = match (a, b) {
        (Ok(Deduplication::Inserted(a)), Ok(Deduplication::Existing(b)))
        | (Ok(Deduplication::Existing(b)), Ok(Deduplication::Inserted(a)))
            if a == b =>
        {
            a
        }
        result => panic!("concurrent enqueue results: {result:?}"),
    };
    assert_eq!(
        store.enqueue(new_job(&jobs, 1, &[8], "restart")).await,
        Err(JobError::IdempotencyConflict)
    );
    assert!(store.claim_next(&[key(2)]).await.unwrap().is_none());

    let worker = JobWorker::new(store.clone(), jobs, 1, TIMEOUT).unwrap();
    let task = tokio::spawn(async move { worker.run_one().await });
    let old = timeout(TIMEOUT, attempts.recv()).await.unwrap().unwrap();
    assert_eq!(
        old,
        AttemptFence {
            job_id: job,
            attempt: 1
        }
    );
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    drop(store);
    drop(owner);

    server.crash();
    server.start(false).await;
    let owner = server.owner().await;
    owner.query(JOB_SCHEMA_V1).await.unwrap().check().unwrap();
    assert_eq!(count(&owner, "mira_job").await, 1);
    assert_eq!(count(&owner, "mira_job_effect").await, 1);

    let store = server.worker().await;
    let jobs = registry(&store, entered, &finish);
    assert_eq!(
        store.enqueue(new_job(&jobs, 1, &[7], "restart")).await,
        Ok(Deduplication::Existing(job))
    );
    let worker = JobWorker::new(store.clone(), jobs.clone(), 1, TIMEOUT).unwrap();
    let recovering = tokio::spawn(async move {
        timeout(TIMEOUT, async {
            loop {
                if let Some(state) = worker.run_one().await.unwrap() {
                    return state;
                }
                sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("restarted worker did not recover the persisted lease")
    });
    let recovered = timeout(TIMEOUT, attempts.recv()).await.unwrap().unwrap();
    assert_eq!(
        recovered,
        AttemptFence {
            job_id: job,
            attempt: 2
        }
    );
    assert_eq!(store.heartbeat(old).await, Err(JobError::StaleAttempt));
    assert_eq!(store.complete(old).await, Err(JobError::StaleAttempt));
    assert_eq!(store.schedule_retry(old).await, Err(JobError::StaleAttempt));
    assert_eq!(
        store.fail(old, Failure::Handler).await,
        Err(JobError::StaleAttempt)
    );
    assert_eq!(store.cancel(old).await, Err(JobError::StaleAttempt));
    assert_eq!(
        store.stage_effect(old, effect("stale")).await,
        Err(JobError::StaleAttempt)
    );
    finish.add_permits(1);
    assert_eq!(recovering.await.unwrap(), JobState::Succeeded);
    assert_eq!(store.request_cancel(job).await, Err(JobError::InvalidState));
    assert_eq!(count(&owner, "mira_job_effect").await, 1);

    let Deduplication::Inserted(racing) = store
        .enqueue(new_job(&jobs, 2, &[7], "race"))
        .await
        .unwrap()
    else {
        panic!("expected a new job");
    };
    assert!(
        racing.0 > job.0,
        "sequence must survive schema replay and restart"
    );
    let barrier = Arc::new(Barrier::new(8));
    let mut claims = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let store = store.clone();
        let barrier = barrier.clone();
        claims.spawn(async move {
            barrier.wait().await;
            store
                .claim_next(&[key(2)])
                .await
                .unwrap()
                .map(|claim| claim.fence)
        });
    }
    let mut winners = Vec::new();
    while let Some(claim) = claims.join_next().await {
        winners.extend(claim.unwrap());
    }
    assert_eq!(
        winners,
        [AttemptFence {
            job_id: racing,
            attempt: 1
        }]
    );
    let fence = winners[0];

    let (stage_a, stage_b) = tokio::join!(
        store.stage_effect(fence, effect("duplicate")),
        store.stage_effect(fence, effect("duplicate")),
    );
    assert!(
        matches!(
            (stage_a, stage_b),
            (
                Ok(Deduplication::Inserted(())),
                Ok(Deduplication::Existing(()))
            ) | (
                Ok(Deduplication::Existing(())),
                Ok(Deduplication::Inserted(()))
            )
        ),
        "{stage_a:?}, {stage_b:?}"
    );

    let conflicting =
        OutboxEffect::new(EffectIdempotencyKey::new("duplicate").unwrap(), vec![1]).unwrap();
    assert_eq!(
        store.stage_effect(fence, conflicting).await,
        Err(JobError::IdempotencyConflict)
    );

    let (stage, cancel) = tokio::join!(
        store.stage_effect(fence, effect("cancel-race")),
        store.request_cancel(racing)
    );
    assert_eq!(cancel, Ok(JobState::CancelRequested));
    assert!(
        matches!(
            stage,
            Ok(Deduplication::Inserted(())) | Err(JobError::CancelRequested)
        ),
        "{stage:?}"
    );
    assert_eq!(
        count(&owner, "mira_job_effect").await,
        2 + u64::from(stage.is_ok())
    );
    assert!(matches!(
        store.heartbeat(fence).await,
        Ok(Heartbeat::CancelRequested { .. })
    ));
    assert_eq!(store.complete(fence).await, Err(JobError::CancelRequested));
    assert_eq!(
        store.stage_effect(fence, effect("after-cancel")).await,
        Err(JobError::CancelRequested)
    );
    store.cancel(fence).await.unwrap();
    assert_eq!(store.complete(fence).await, Err(JobError::StaleAttempt));

    let Deduplication::Inserted(dead) = store
        .enqueue(new_job(&jobs, 2, &[7], "redrive"))
        .await
        .unwrap()
    else {
        panic!("expected a new job");
    };
    let first = store.claim_next(&[key(2)]).await.unwrap().unwrap().fence;
    assert_eq!(
        store.stage_effect(first, effect("across-redrive")).await,
        Ok(Deduplication::Inserted(()))
    );
    assert_eq!(
        store.schedule_retry(first).await,
        Ok(JobState::RetryScheduled)
    );
    let second = timeout(TIMEOUT, async {
        loop {
            if let Some(claim) = store.claim_next(&[key(2)]).await.unwrap() {
                break claim.fence;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(second.attempt, 2);
    assert_eq!(store.schedule_retry(second).await, Ok(JobState::Failed));
    let failed = store.failed_job(dead).await.unwrap().unwrap();
    let denied = RedriveRequest::new("viewer", "retry durable job").unwrap();
    assert!(matches!(
        AuthorizedRedrive::authorize(failed.clone(), denied, &Operator),
        Err(JobError::RedriveDenied)
    ));
    let authorize = || {
        AuthorizedRedrive::authorize(
            failed.clone(),
            RedriveRequest::new("fixture-operator", "retry durable job").unwrap(),
            &Operator,
        )
        .unwrap()
    };
    let audit_id = RecordId::new(
        "mira_job_redrive",
        Array::from(vec![dead.0.to_string(), "2".to_string()]),
    );
    owner
        .query(
            "CREATE $audit SET job = $job, attempt = 2, attempt_limit = 4,
        actor = 'fixture-operator', reason = 'collision fixture', requeued_at = time::now()",
        )
        .bind(("audit", audit_id.clone()))
        .bind(("job", RecordId::new("mira_job", dead.0 as i64)))
        .await
        .unwrap()
        .check()
        .unwrap();
    assert!(matches!(
        store.redrive(authorize()).await,
        Err(JobError::StoreUnavailable)
    ));
    assert_eq!(store.failed_job(dead).await.unwrap(), Some(failed.clone()));
    owner
        .query("DELETE $audit")
        .bind(("audit", audit_id))
        .await
        .unwrap()
        .check()
        .unwrap();

    assert_eq!(store.redrive(authorize()).await.unwrap().attempt_limit, 4);
    assert!(matches!(
        store.redrive(authorize()).await,
        Err(JobError::RedriveDenied)
    ));
    assert_eq!(count(&owner, "mira_job_redrive").await, 1);
    let third = store.claim_next(&[key(2)]).await.unwrap().unwrap().fence;
    assert_eq!(
        third,
        AttemptFence {
            job_id: dead,
            attempt: 3
        }
    );
    assert_eq!(
        store.stage_effect(third, effect("across-redrive")).await,
        Ok(Deduplication::Existing(()))
    );
    store.complete(third).await.unwrap();
}
