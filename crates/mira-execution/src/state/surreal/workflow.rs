use super::{Definition, ResultInTx, SurrealJobStore, Tx, TxError, create, enqueue_job, fetch};
use crate::workflow::{
    MAX_WORKFLOW_STEPS, WorkflowCheckpoint, WorkflowDefinition, WorkflowId, WorkflowSignal,
    WorkflowState, WorkflowStatus, WorkflowStep,
};
use crate::{Deduplication, JobError, JobKey, JobName, JobState, MAX_PAYLOAD_BYTES, NewJob};
use std::time::Duration;
use surrealdb::Surreal;
use surrealdb::engine::remote::ws::Client;
use surrealdb::types::{Array, Bytes, RecordId, RecordIdKey, SurrealValue, object};

/// Operator migration for workflows. Apply after [super::JOB_SCHEMA_V1].
pub const WORKFLOW_SCHEMA_V1: &str = include_str!("../../../migrations/0002_workflows.surql");

/// A workflow drive operation is bounded to one transition. Drive work by
/// run ID or poll persisted runnable work separately from the job worker. An accepted signal
/// durably advances one event cursor without allocating a worker slot.
pub struct SurrealWorkflowStore {
    storage: SurrealJobStore,
}

impl SurrealWorkflowStore {
    /// Use a trusted, scoped worker session as for [SurrealJobStore].
    pub fn new(db: &Surreal<Client>, operation_timeout: Duration) -> Result<Self, JobError> {
        Ok(Self {
            storage: SurrealJobStore::new(db, operation_timeout)?,
        })
    }

    /// Starts an immutable plan or returns the status of the same retained run.
    pub async fn start(
        &self,
        id: &WorkflowId,
        definition: &WorkflowDefinition,
    ) -> Result<WorkflowStatus, JobError> {
        let plan: Vec<_> = definition.steps().iter().map(StoredStep::from).collect();
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = start(&tx, id, definition.key(), &plan).await;
                finish(tx, result).await
            })
            .await
    }

    pub async fn status(&self, id: &WorkflowId) -> Result<WorkflowStatus, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = async { read_run(&tx, id).await?.status().map_err(Into::into) }.await;
                finish(tx, result).await
            })
            .await
    }

    /// Activates a ready step or records the terminal outcome of its job.
    pub async fn advance(&self, id: &WorkflowId) -> Result<WorkflowStatus, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = advance(&tx, id).await;
                finish(tx, result).await
            })
            .await
    }

    /// Discovers one actionable run from persisted state and drives its next
    /// transition. Waiting runs and jobs with unsettled outcomes are skipped.
    pub async fn advance_next(&self) -> Result<Option<(WorkflowId, WorkflowStatus)>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = advance_next(&tx).await;
                finish(tx, result).await
            })
            .await
    }

    /// Accepts an event only for the active named wait at its exact position.
    /// A duplicate is acknowledged even if the workflow has since advanced.
    /// An early or misaddressed event returns [JobError::InvalidState].
    pub async fn signal(
        &self,
        id: &WorkflowId,
        signal: &WorkflowSignal,
    ) -> Result<Deduplication<()>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = accept_signal(&tx, id, signal).await;
                finish(tx, result).await
            })
            .await
    }

    /// Reads a committed step outcome or a consumed event.
    pub async fn checkpoint(
        &self,
        id: &WorkflowId,
        step: u32,
    ) -> Result<Option<WorkflowCheckpoint>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = read_checkpoint(&tx, id, step).await;
                finish(tx, result).await
            })
            .await
    }
}

async fn finish<T>(tx: Tx, result: ResultInTx<T>) -> ResultInTx<T> {
    match result {
        Ok(value) => {
            tx.commit().await?;
            Ok(value)
        }
        Err(error) => {
            tx.cancel().await?;
            Err(error)
        }
    }
}

fn run_id(id: &WorkflowId) -> RecordId {
    RecordId::new("mira_workflow", id.as_str())
}

fn checkpoint_id(id: &WorkflowId, step: u32) -> RecordId {
    RecordId::new(
        "mira_workflow_checkpoint",
        Array::from(vec![id.as_str().to_owned(), step.to_string()]),
    )
}

fn event_id(id: &WorkflowId, event: &str) -> RecordId {
    RecordId::new("mira_workflow_event", Array::from(vec![id.as_str(), event]))
}

#[derive(Clone, PartialEq, Eq, SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct StoredStep {
    job: Option<Definition>,
    input: Option<Bytes>,
    event: Option<String>,
}

impl From<&WorkflowStep> for StoredStep {
    fn from(step: &WorkflowStep) -> Self {
        match step {
            WorkflowStep::Job(job) => Self {
                job: Some(Definition::encode(job.definition())),
                input: Some(Bytes::from(job.payload().to_vec())),
                event: None,
            },
            WorkflowStep::Wait(event) => Self {
                job: None,
                input: None,
                event: Some(event.as_str().to_owned()),
            },
        }
    }
}

impl StoredStep {
    fn decode_job(&self) -> Result<NewJob, JobError> {
        let (Some(job), Some(input), None) = (&self.job, &self.input, &self.event) else {
            return Err(JobError::StoreUnavailable);
        };
        NewJob::from_definition(job.decode()?, input.to_vec(), None)
            .map_err(|_| JobError::StoreUnavailable)
    }

    fn event_name(&self) -> Result<JobName, JobError> {
        let (None, None, Some(event)) = (&self.job, &self.input, &self.event) else {
            return Err(JobError::StoreUnavailable);
        };
        JobName::new(event).map_err(|_| JobError::StoreUnavailable)
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Run {
    name: String,
    version: u32,
    plan: Vec<StoredStep>,
    phase: String,
    cursor: u32,
    active_job: Option<RecordId>,
    revision: i64,
}

impl Run {
    fn key(&self) -> Result<JobKey, JobError> {
        JobName::new(&self.name)
            .and_then(|name| JobKey::new(name, self.version))
            .map_err(|_| JobError::StoreUnavailable)
    }

    fn step(&self) -> Result<&StoredStep, JobError> {
        self.plan
            .get(self.cursor as usize)
            .ok_or(JobError::StoreUnavailable)
    }

    fn status(&self) -> Result<WorkflowStatus, JobError> {
        if self.plan.is_empty() || self.plan.len() > MAX_WORKFLOW_STEPS {
            return Err(JobError::StoreUnavailable);
        }
        let state = match (self.phase.as_str(), &self.active_job) {
            ("ready", None) if self.step().is_ok() => WorkflowState::Ready,
            ("running_job", Some(job)) if self.step()?.job.is_some() => {
                WorkflowState::RunningJob(super::job_id(job)?)
            }
            ("waiting_event", None) => WorkflowState::WaitingEvent(self.step()?.event_name()?),
            ("succeeded", None) if self.cursor as usize == self.plan.len() => {
                WorkflowState::Succeeded
            }
            ("failed", None) if self.step()?.job.is_some() => WorkflowState::Failed,
            _ => return Err(JobError::StoreUnavailable),
        };
        Ok(WorkflowStatus {
            definition: self.key()?,
            cursor: self.cursor,
            state,
        })
    }

    fn next(&mut self) {
        // The cursor is within a validated plan of at most MAX_WORKFLOW_STEPS.
        self.cursor += 1;
        self.active_job = None;
        self.phase = if self.cursor as usize == self.plan.len() {
            "succeeded"
        } else {
            "ready"
        }
        .into();
    }
}

async fn find_run(tx: &Tx, id: &WorkflowId) -> ResultInTx<Option<Run>> {
    fetch(
        tx.query("SELECT * FROM ONLY $run")
            .bind(("run", run_id(id))),
        0,
    )
    .await
}

async fn read_run(tx: &Tx, id: &WorkflowId) -> ResultInTx<Run> {
    find_run(tx, id)
        .await?
        .ok_or_else(|| JobError::NotFound.into())
}

async fn start(
    tx: &Tx,
    id: &WorkflowId,
    key: &JobKey,
    plan: &[StoredStep],
) -> ResultInTx<WorkflowStatus> {
    if let Some(run) = find_run(tx, id).await? {
        if run.key()? != *key || run.plan != plan {
            return Err(JobError::IdempotencyConflict.into());
        }
        return Ok(run.status()?);
    }
    let id = run_id(id);
    let rows: Vec<RecordId> = fetch(
        tx.query("INSERT IGNORE INTO mira_workflow $record RETURN VALUE id")
            .bind((
                "record",
                object! {
                    id: id.clone(),
                    name: key.name().as_str(),
                    version: key.version(),
                    plan: plan.to_vec(),
                    phase: "ready",
                    cursor: 0_i64,
                    revision: 0_i64,
                },
            )),
        0,
    )
    .await?;
    if rows != [id] {
        return Err(TxError::Conflict);
    }
    Ok(WorkflowStatus {
        definition: key.clone(),
        cursor: 0,
        state: WorkflowState::Ready,
    })
}

async fn save(tx: &Tx, id: &WorkflowId, run: &Run) -> ResultInTx<()> {
    let id = run_id(id);
    let rows: Vec<RecordId> = fetch(
        tx.query(
            "UPDATE $run SET phase = $phase, cursor = $cursor, active_job = $job,
                  revision += 1 WHERE revision = $revision RETURN VALUE id",
        )
        .bind(("run", id.clone()))
        .bind(("phase", run.phase.clone()))
        .bind(("cursor", run.cursor))
        .bind(("job", run.active_job.clone()))
        .bind(("revision", run.revision)),
        0,
    )
    .await?;
    if rows != [id] {
        return Err(TxError::Conflict);
    }
    Ok(())
}

async fn advance_next(tx: &Tx) -> ResultInTx<Option<(WorkflowId, WorkflowStatus)>> {
    let rows: Vec<RecordId> = fetch(tx.query(
        "SELECT VALUE id FROM mira_workflow WHERE phase = 'ready' OR
         (phase = 'running_job' AND active_job.progress.state IN ['succeeded', 'failed', 'cancelled'])
         ORDER BY id LIMIT 1"
    ), 0).await?;
    let Some(record) = rows.into_iter().next() else {
        return Ok(None);
    };
    let RecordIdKey::String(key) = record.key else {
        return Err(JobError::StoreUnavailable.into());
    };
    let id = WorkflowId::new(&key).map_err(|_| JobError::StoreUnavailable)?;
    let status = advance(tx, &id).await?;
    Ok(Some((id, status)))
}

async fn advance(tx: &Tx, id: &WorkflowId) -> ResultInTx<WorkflowStatus> {
    let mut run = read_run(tx, id).await?;
    let status = run.status()?;
    match status.state {
        WorkflowState::Ready => {
            let step = run.step()?;
            if step.event.is_some() {
                step.event_name()?;
                run.phase = "waiting_event".into();
            } else {
                let job = step.decode_job()?;
                let Deduplication::Inserted(job) = enqueue_job(tx, &job).await? else {
                    return Err(JobError::StoreUnavailable.into());
                };
                let id = super::db_id(job)?;
                let rows: Vec<bool> = fetch(
                    tx.query("UPDATE $job SET workflow_owned = true RETURN VALUE workflow_owned")
                        .bind(("job", id.clone())),
                    0,
                )
                .await?;
                if rows != [true] {
                    return Err(JobError::StoreUnavailable.into());
                }
                run.phase = "running_job".into();
                run.active_job = Some(id);
            }
        }
        WorkflowState::RunningJob(job) => {
            let job = super::db_id(job)?;
            let phase: Option<String> = fetch(
                tx.query("SELECT VALUE progress.state FROM ONLY $job")
                    .bind(("job", job.clone())),
                0,
            )
            .await?;
            // Workflow-owned jobs cannot be redriven, so a terminal outcome
            // stays valid even if another transaction reads it concurrently.
            let phase = match phase.as_deref() {
                Some(phase @ ("succeeded" | "failed" | "cancelled")) => phase,
                Some("queued" | "running" | "retry_scheduled" | "cancel_requested") => {
                    return Ok(status);
                }
                _ => return Err(JobError::StoreUnavailable.into()),
            };
            create(
                tx,
                checkpoint_id(id, run.cursor),
                object! {
                    run: run_id(id), step: run.cursor, job: job, outcome: phase,
                },
            )
            .await?;
            if phase == "succeeded" {
                run.next();
            } else {
                run.phase = "failed".into();
                run.active_job = None;
            }
        }
        WorkflowState::WaitingEvent(_) | WorkflowState::Succeeded | WorkflowState::Failed => {
            return Ok(status);
        }
    }
    save(tx, id, &run).await?;
    Ok(run.status()?)
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct StoredEvent {
    step: u32,
    event_id: String,
    name: String,
    payload: Bytes,
}

async fn read_event(tx: &Tx, id: RecordId) -> ResultInTx<Option<StoredEvent>> {
    fetch(
        tx.query("SELECT step, event_id, name, payload FROM ONLY $event")
            .bind(("event", id)),
        0,
    )
    .await
}

async fn accept_signal(
    tx: &Tx,
    id: &WorkflowId,
    signal: &WorkflowSignal,
) -> ResultInTx<Deduplication<()>> {
    let mut run = read_run(tx, id).await?;
    let event = event_id(id, signal.id());
    if let Some(previous) = read_event(tx, event.clone()).await? {
        return if previous.step == signal.step()
            && previous.name == signal.name().as_str()
            && previous.payload.as_ref() == signal.payload()
        {
            Ok(Deduplication::Existing(()))
        } else {
            Err(JobError::IdempotencyConflict.into())
        };
    }

    if run.cursor != signal.step()
        || run.status()?.state != WorkflowState::WaitingEvent(signal.name().clone())
    {
        return Err(JobError::InvalidState.into());
    }
    run.next();
    save(tx, id, &run).await?;
    create(
        tx,
        event.clone(),
        object! {
            run: run_id(id), step: signal.step(), event_id: signal.id(),
            name: signal.name().as_str(), payload: Bytes::from(signal.payload().to_vec()),
        },
    )
    .await?;
    create(
        tx,
        checkpoint_id(id, signal.step()),
        object! {
            run: run_id(id), step: signal.step(), event: event,
        },
    )
    .await?;
    Ok(Deduplication::Inserted(()))
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct StoredCheckpoint {
    job: Option<RecordId>,
    outcome: Option<String>,
    event: Option<RecordId>,
}

async fn read_checkpoint(
    tx: &Tx,
    id: &WorkflowId,
    step: u32,
) -> ResultInTx<Option<WorkflowCheckpoint>> {
    let row: Option<StoredCheckpoint> = fetch(
        tx.query("SELECT job, outcome, event FROM ONLY $checkpoint")
            .bind(("checkpoint", checkpoint_id(id, step))),
        0,
    )
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let checkpoint = match (row.job, row.outcome.as_deref(), row.event) {
        (Some(job), Some(phase), None) => WorkflowCheckpoint::Job {
            job: super::job_id(&job)?,
            outcome: match phase {
                "succeeded" => JobState::Succeeded,
                "failed" => JobState::Failed,
                "cancelled" => JobState::Cancelled,
                _ => return Err(JobError::StoreUnavailable.into()),
            },
        },
        (None, None, Some(event)) => {
            let event = read_event(tx, event)
                .await?
                .ok_or(JobError::StoreUnavailable)?;
            if event.step != step || event.payload.len() > MAX_PAYLOAD_BYTES {
                return Err(JobError::StoreUnavailable.into());
            }
            WorkflowCheckpoint::Event {
                id: event.event_id,
                name: JobName::new(&event.name).map_err(|_| JobError::StoreUnavailable)?,
                payload: event.payload.to_vec(),
            }
        }
        _ => return Err(JobError::StoreUnavailable.into()),
    };
    Ok(Some(checkpoint))
}
