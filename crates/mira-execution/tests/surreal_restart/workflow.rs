use super::*;
use mira_execution::workflow::*;

struct CheckpointJob;

impl Job for CheckpointJob {
    type Input = bool;

    fn decode(&self, payload: &[u8]) -> Result<bool, InvalidPayload> {
        match payload {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(InvalidPayload),
        }
    }

    async fn run(&self, _: JobContext, fail: bool) -> Result<(), HandlerError> {
        if fail {
            Err(HandlerError::Permanent)
        } else {
            Ok(())
        }
    }
}

fn workflow_key() -> JobKey {
    JobKey::new(JobName::new("fixture.workflow").unwrap(), 1).unwrap()
}

fn definitions() -> Arc<JobRegistry> {
    let mut jobs = JobRegistry::default();
    jobs.register(definition(2), CheckpointJob).unwrap();
    Arc::new(jobs)
}

fn step(jobs: &JobRegistry, fail: bool) -> WorkflowStep {
    WorkflowStep::job(jobs, &key(2), vec![u8::from(fail)]).unwrap()
}

fn event_name() -> JobName {
    JobName::new("approval").unwrap()
}

fn signal(id: &str, step: u32, payload: &[u8]) -> WorkflowSignal {
    WorkflowSignal::new(id, step, event_name(), payload.to_vec()).unwrap()
}

async fn workflow_store(server: &Server) -> SurrealWorkflowStore {
    SurrealWorkflowStore::new(&server.runtime().await, TIMEOUT).unwrap()
}

async fn work_one(server: &Server, expected: JobState) {
    let worker = JobWorker::new(server.worker().await, definitions(), 1, TIMEOUT).unwrap();
    assert_eq!(worker.run_one().await, Ok(Some(expected)));
    assert_eq!(worker.run_one().await, Ok(None));
}

fn running_job(status: WorkflowStatus, step: u32) -> JobId {
    assert_eq!(status.cursor, step);
    match status.state {
        WorkflowState::RunningJob(job) => job,
        state => panic!("expected a job in flight, got {state:?}"),
    }
}

#[tokio::test]
#[ignore = "requires the approved SurrealDB binary and an isolated loopback environment"]
async fn live_workflow_checkpoints_and_waits_survive_restarts() {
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
    owner.query(JOB_SCHEMA_V1).await.unwrap().check().unwrap();
    let jobs = definitions();
    let old_store = server.worker().await;
    let legacy_job = NewJob::new(&jobs, &key(2), vec![0], None).unwrap();
    assert!(matches!(
        old_store.enqueue(legacy_job).await,
        Ok(Deduplication::Inserted(_))
    ));
    drop(old_store);
    owner
        .query(WORKFLOW_SCHEMA_V1)
        .await
        .unwrap()
        .check()
        .unwrap();
    drop(owner);
    work_one(&server, JobState::Succeeded).await;

    let store = workflow_store(&server).await;
    let id = WorkflowId::new("workflow-restart").unwrap();
    let plan = WorkflowDefinition::new(
        workflow_key(),
        vec![
            step(&jobs, false),
            WorkflowStep::wait(event_name()),
            step(&jobs, false),
            WorkflowStep::wait(event_name()),
        ],
    )
    .unwrap();
    let (a, b) = tokio::join!(store.start(&id, &plan), store.start(&id, &plan));
    assert_eq!(a, b);
    assert_eq!(a.unwrap().state, WorkflowState::Ready);
    let altered =
        WorkflowDefinition::new(workflow_key(), vec![WorkflowStep::wait(event_name())]).unwrap();
    assert_eq!(
        store.start(&id, &altered).await,
        Err(JobError::IdempotencyConflict)
    );
    let first_event = signal("first-event", 1, b"approved");
    assert_eq!(
        store.signal(&id, &first_event).await,
        Err(JobError::InvalidState)
    );

    let (a, b, c) = tokio::join!(store.advance(&id), store.advance(&id), store.advance(&id));
    let first = running_job(a.unwrap(), 0);
    assert_eq!(running_job(b.unwrap(), 0), first);
    assert_eq!(running_job(c.unwrap(), 0), first);
    assert_eq!(count(&server.owner().await, "mira_job").await, 2);
    assert!(store.advance_next().await.unwrap().is_none());
    work_one(&server, JobState::Succeeded).await;
    assert!(store.checkpoint(&id, 0).await.unwrap().is_none());
    drop(store);

    // The job settled before the workflow observed its result.
    server.crash();
    server.start(false).await;
    let store = workflow_store(&server).await;
    assert_eq!(running_job(store.status(&id).await.unwrap(), 0), first);
    let (discovered, first_transition) = store.advance_next().await.unwrap().unwrap();
    assert_eq!(discovered.as_str(), id.as_str());
    assert_eq!(
        (first_transition.cursor, first_transition.state),
        (1, WorkflowState::Ready)
    );
    assert!(matches!(
        store.checkpoint(&id, 0).await.unwrap(),
        Some(WorkflowCheckpoint::Job { job, outcome: JobState::Succeeded }) if job == first
    ));
    assert_eq!(
        store.advance(&id).await.unwrap().state,
        WorkflowState::WaitingEvent(event_name())
    );
    let idle = JobWorker::new(server.worker().await, definitions(), 1, TIMEOUT).unwrap();
    assert_eq!(idle.run_one().await, Ok(None));
    assert!(store.advance_next().await.unwrap().is_none());
    drop(store);

    // The wait commits before its external event exists.
    server.crash();
    server.start(false).await;
    let owner = server.owner().await;
    owner
        .query(WORKFLOW_SCHEMA_V1)
        .await
        .unwrap()
        .check()
        .unwrap();
    let store = workflow_store(&server).await;
    let waiting = store.status(&id).await.unwrap();
    assert_eq!(waiting.cursor, 1);
    assert_eq!(waiting.state, WorkflowState::WaitingEvent(event_name()));
    assert_eq!(
        store.signal(&id, &signal("later", 3, b"early")).await,
        Err(JobError::InvalidState)
    );
    let wrong_name =
        WorkflowSignal::new("wrong-name", 1, JobName::new("different").unwrap(), vec![]).unwrap();
    assert_eq!(
        store.signal(&id, &wrong_name).await,
        Err(JobError::InvalidState)
    );
    let missing = WorkflowId::new("missing-run").unwrap();
    assert_eq!(
        store.signal(&missing, &first_event).await,
        Err(JobError::NotFound)
    );

    // A conflict creating the checkpoint must roll back both event and cursor.
    let checkpoint_id = RecordId::new(
        "mira_workflow_checkpoint",
        Array::from(vec![id.as_str(), "1"]),
    );
    owner
        .query("CREATE $checkpoint SET run = $run, step = 1")
        .bind(("checkpoint", checkpoint_id.clone()))
        .bind(("run", RecordId::new("mira_workflow", id.as_str())))
        .await
        .unwrap()
        .check()
        .unwrap();
    assert_eq!(
        store.signal(&id, &first_event).await,
        Err(JobError::StoreUnavailable)
    );
    assert_eq!(store.status(&id).await.unwrap(), waiting);
    assert_eq!(count(&owner, "mira_workflow_event").await, 0);
    owner
        .query("DELETE $checkpoint")
        .bind(("checkpoint", checkpoint_id))
        .await
        .unwrap()
        .check()
        .unwrap();
    let (a, b) = tokio::join!(
        store.signal(&id, &first_event),
        store.signal(&id, &first_event)
    );
    assert!(
        matches!(
            (a, b),
            (
                Ok(Deduplication::Inserted(())),
                Ok(Deduplication::Existing(()))
            ) | (
                Ok(Deduplication::Existing(())),
                Ok(Deduplication::Inserted(()))
            )
        ),
        "{a:?}, {b:?}"
    );
    drop(store);
    drop(owner);

    // Receipt, bytes, and next cursor survive another hard restart.
    server.crash();
    server.start(false).await;
    let store = workflow_store(&server).await;
    assert_eq!(
        store.signal(&id, &first_event).await,
        Ok(Deduplication::Existing(()))
    );
    assert_eq!(
        store
            .signal(&id, &signal("first-event", 1, b"different"))
            .await,
        Err(JobError::IdempotencyConflict)
    );
    let ready = store.status(&id).await.unwrap();
    assert_eq!((ready.cursor, ready.state), (2, WorkflowState::Ready));
    assert!(matches!(
        store.checkpoint(&id, 1).await.unwrap(),
        Some(WorkflowCheckpoint::Event { id, name, payload })
            if id == "first-event" && name == event_name() && payload == b"approved"
    ));

    let second = running_job(store.advance(&id).await.unwrap(), 2);
    assert_ne!(second, first);
    work_one(&server, JobState::Succeeded).await;
    assert_eq!(store.advance(&id).await.unwrap().cursor, 3);
    assert_eq!(
        store.advance(&id).await.unwrap().state,
        WorkflowState::WaitingEvent(event_name())
    );
    assert_eq!(
        store.signal(&id, &first_event).await,
        Ok(Deduplication::Existing(()))
    );
    assert_eq!(
        store
            .signal(&id, &signal("first-event", 3, b"approved"))
            .await,
        Err(JobError::IdempotencyConflict)
    );
    assert_eq!(store.status(&id).await.unwrap().cursor, 3);
    assert_eq!(
        store.signal(&id, &signal("later", 3, b"final")).await,
        Ok(Deduplication::Inserted(()))
    );
    let done = store.advance(&id).await.unwrap();
    assert_eq!((done.cursor, done.state), (4, WorkflowState::Succeeded));
    assert_eq!(
        count(&server.owner().await, "mira_workflow_checkpoint").await,
        4
    );

    let failing = WorkflowId::new("failing-run").unwrap();
    let fail_plan = WorkflowDefinition::new(workflow_key(), vec![step(&jobs, true)]).unwrap();
    store.start(&failing, &fail_plan).await.unwrap();
    let failed_job = running_job(store.advance(&failing).await.unwrap(), 0);
    work_one(&server, JobState::Failed).await;
    let job_store = server.worker().await;
    let failed = job_store.failed_job(failed_job).await.unwrap().unwrap();
    let authorized = AuthorizedRedrive::authorize(
        failed,
        RedriveRequest::new("fixture-operator", "workflow owned").unwrap(),
        &Operator,
    )
    .unwrap();
    assert!(matches!(
        job_store.redrive(authorized).await,
        Err(JobError::RedriveDenied)
    ));
    let legacy = server
        .runtime()
        .await
        .query("UPDATE $job SET progress.state = 'queued'")
        .bind(("job", RecordId::new("mira_job", failed_job.0 as i64)))
        .await
        .unwrap()
        .check();
    let rejection = legacy.expect_err("database must reject legacy redrive");
    assert!(
        std::iter::successors(Some(&rejection), |error| error.cause())
            .any(|error| error.message().contains("workflow-owned job is terminal")),
        "{rejection:?}"
    );
    assert_eq!(
        store.advance(&failing).await.unwrap().state,
        WorkflowState::Failed
    );
    assert!(matches!(
        store.checkpoint(&failing, 0).await.unwrap(),
        Some(WorkflowCheckpoint::Job { job, outcome: JobState::Failed }) if job == failed_job
    ));
    assert_eq!(
        store.advance(&failing).await.unwrap().state,
        WorkflowState::Failed
    );
}
