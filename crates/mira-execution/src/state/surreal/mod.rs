//! Durable job storage for a selected SurrealDB database over the remote SDK.

pub mod agent;
mod row;
mod workflow;

pub use workflow::{SurrealWorkflowStore, WORKFLOW_SCHEMA_V1};

use self::row::{Definition, Progress, Row, datetime, db_id, job_id, kind};
use super::{JobRecord, State};
use crate::{
    AttemptFence, AuthorizedRedrive, ClaimedJob, Deduplication, FailedJob, Failure, Heartbeat,
    JobError, JobId, JobKey, JobState, JobStore, NewJob, OutboxEffect, RedriveAudit,
};
use std::future::Future;
use std::time::{Duration, SystemTime};
use surrealdb::engine::remote::ws::Client;
use surrealdb::method::{Query, Transaction};
use surrealdb::types::{
    Array, Bytes, Datetime, Object, QueryError, RecordId, SurrealValue, object,
};
use surrealdb::{Error, Surreal};
use tokio::time::{sleep, timeout};

/// First execution schema migration. Apply as an operator before worker start.
pub const JOB_SCHEMA_V1: &str = include_str!("../../../migrations/0001_jobs.surql");

const MAX_TRANSACTION_ATTEMPTS: u32 = 4;
const MAX_RECOVERY_BATCH: usize = 32;
const GUARD_REJECTED: &str = "mira_job_write_guard_rejected";

type Tx = Transaction<Client>;
type ResultInTx<T> = Result<T, TxError>;

enum TxError {
    Conflict,
    Job(JobError),
}

impl From<JobError> for TxError {
    fn from(error: JobError) -> Self {
        Self::Job(error)
    }
}

impl From<Error> for TxError {
    fn from(error: Error) -> Self {
        if error.query_details() == Some(&QueryError::TransactionConflict)
            || (error.is_thrown()
                && error.message().strip_prefix("An error occurred: ") == Some(GUARD_REJECTED))
        {
            Self::Conflict
        } else {
            Self::Job(JobError::StoreUnavailable)
        }
    }
}

/// Construct from an authenticated SDK session scoped to a migrated database
/// dedicated to the application's trust boundary. The runtime principal is
/// trusted to write execution tables. Use a separate principal for migrations.
///
/// The server clock must progress without backward steps, including on restart.
pub struct SurrealJobStore {
    db: Surreal<Client>,
    operation_timeout: Duration,
}

impl SurrealJobStore {
    pub fn new(db: &Surreal<Client>, operation_timeout: Duration) -> Result<Self, JobError> {
        if operation_timeout.is_zero() || operation_timeout > Duration::from_secs(60) {
            return Err(JobError::InvalidPolicy);
        }
        // SDK Clone creates an independent session with the current scope.
        Ok(Self {
            db: db.clone(),
            operation_timeout,
        })
    }

    /// Read the snapshot a trusted caller can pass to its redrive policy.
    pub async fn failed_job(&self, job: JobId) -> Result<Option<FailedJob>, JobError> {
        self.retry(|| async {
            Ok(self
                .read_job(db_id(job)?)
                .await?
                .and_then(|row| row.record.failed_job()))
        })
        .await
    }

    async fn retry<T, F>(&self, operation: impl Fn() -> F) -> Result<T, JobError>
    where
        F: Future<Output = ResultInTx<T>>,
    {
        timeout(self.operation_timeout, async {
            for attempt in 1..=MAX_TRANSACTION_ATTEMPTS {
                match operation().await {
                    Ok(value) => return Ok(value),
                    Err(TxError::Job(error)) => return Err(error),
                    Err(TxError::Conflict) if attempt < MAX_TRANSACTION_ATTEMPTS => {
                        sleep(Duration::from_millis(5 * u64::from(attempt))).await;
                    }
                    Err(TxError::Conflict) => break,
                }
            }
            Err(JobError::StoreUnavailable)
        })
        .await
        .map_err(|_| JobError::StoreTimeout)?
    }

    async fn clock(&self) -> ResultInTx<Datetime> {
        let now: Option<Datetime> = fetch(self.db.query("RETURN time::now()"), 0).await?;
        now.ok_or_else(|| JobError::StoreUnavailable.into())
    }

    async fn read_job(&self, id: RecordId) -> ResultInTx<Option<VersionedJob>> {
        let row: Option<Row> = fetch(
            self.db
                .query("SELECT id, definition, progress, revision, workflow_owned FROM ONLY $job")
                .bind(("job", id)),
            0,
        )
        .await?;
        row.map(|row| row.decode(false))
            .transpose()
            .map_err(Into::into)
    }

    async fn read_fenced(&self, fence: AttemptFence) -> ResultInTx<VersionedJob> {
        let id = db_id(fence.job_id).map_err(|_| JobError::StaleAttempt)?;
        self.read_job(id)
            .await?
            .ok_or_else(|| JobError::StaleAttempt.into())
    }

    async fn fenced<T>(
        &self,
        fence: AttemptFence,
        transition: impl Fn(&mut JobRecord, SystemTime) -> Result<T, JobError> + Sync,
    ) -> Result<T, JobError> {
        self.retry(|| async {
            let mut row = self.read_fenced(fence).await?;
            let now = self.clock().await?;
            let guard = Guard::live(&row.record)?;
            let result = transition(&mut row.record, now.into_inner().into())?;
            self.write(&row, now, guard, None).await?;
            Ok(result)
        })
        .await
    }

    async fn write(
        &self,
        row: &VersionedJob,
        sampled_at: Datetime,
        guard: Guard,
        insert: Option<(RecordId, Object)>,
    ) -> ResultInTx<()> {
        let id = db_id(row.record.id)?;
        let (target, fields) = insert.unzip();
        // CAS ties the Rust state transition to the exact persisted snapshot.
        // A revision write also serializes cross-table effects with cancellation.
        // Run the final checks and COMMIT in one RPC to avoid a client-side gap.
        let query = format!(
            "BEGIN TRANSACTION;
             LET $checked = time::now();
             LET $changed = UPDATE $job SET progress = $next, revision += 1
                 WHERE revision = $revision AND $checked >= $sampled AND {} RETURN VALUE id;
             IF $changed != [$job] {{ THROW '{GUARD_REJECTED}'; }};
             IF $target IS NOT NONE {{
                 LET $written = CREATE $target CONTENT $fields RETURN VALUE id;
                 IF $written != [$target] {{ THROW 'mira_job_insert_unconfirmed'; }};
             }};
             LET $committing = time::now();
             IF $committing < $checked OR ($live_until IS NOT NONE AND $live_until <= $committing) {{
                 THROW '{GUARD_REJECTED}';
             }};
             COMMIT TRANSACTION;",
            guard.sql()
        );
        let mut response = self
            .db
            .query(query)
            .bind(("job", id))
            .bind(("revision", row.revision))
            .bind(("sampled", sampled_at))
            .bind(("next", Progress::encode(&row.record)?))
            .bind(("target", target))
            .bind(("fields", fields))
            .bind(("live_until", guard.live_until(&row.record)?))
            .await?;
        let errors = response.take_errors();
        if errors.is_empty() {
            return Ok(());
        }
        let mut conflict = false;
        for error in errors.into_values() {
            if matches!(
                error.query_details(),
                Some(QueryError::Cancelled | QueryError::NotExecuted)
            ) {
                continue;
            }
            match TxError::from(error) {
                TxError::Conflict => conflict = true,
                TxError::Job(error) => return Err(error.into()),
            }
        }
        if conflict {
            Err(TxError::Conflict)
        } else {
            Err(JobError::StoreUnavailable.into())
        }
    }

    async fn reclaim_one(&self) -> Result<bool, JobError> {
        self.retry(|| async {
            let now = self.clock().await?;
            let rows: Vec<Row> = fetch(self.db.query(
                "SELECT id, definition, progress, revision FROM mira_job
                 WHERE progress.state IN ['running', 'cancel_requested'] AND progress.expires_at <= $now
                 ORDER BY progress.expires_at, id LIMIT 1"
            ).bind(("now", now)), 0).await?;
            let Some(row) = rows.into_iter().next() else { return Ok(false); };
            let mut row = row.decode(false)?;
            if !row.record.reclaim_expired(now.into_inner().into())? {
                return Err(JobError::StoreUnavailable.into());
            }
            self.write(&row, now, Guard::Expired, None).await?;
            Ok(true)
        }).await
    }
}

struct VersionedJob {
    record: JobRecord,
    revision: i64,
    workflow_owned: bool,
}

#[derive(Clone, Copy)]
enum Guard {
    None,
    Claim,
    Live(SystemTime),
    Expired,
}

impl Guard {
    fn live(record: &JobRecord) -> Result<Self, JobError> {
        match record.state {
            State::Running(lease) | State::CancelRequested(lease) => {
                Ok(Self::Live(lease.expires_at))
            }
            _ => Err(JobError::StaleAttempt),
        }
    }

    fn live_until(self, record: &JobRecord) -> Result<Option<Datetime>, JobError> {
        let next = match record.state {
            State::Running(lease) => Some(lease.expires_at),
            _ => None,
        };
        let cutoff = match self {
            Self::Claim => next,
            Self::Live(old) => Some(next.map_or(old, |next| old.min(next))),
            _ => None,
        };
        cutoff.map(datetime).transpose()
    }

    fn sql(self) -> &'static str {
        match self {
            Self::None => "true",
            Self::Claim => "(progress.state = 'queued' OR progress.ready_at <= $checked)",
            Self::Live(_) => "progress.expires_at > $checked",
            Self::Expired => "progress.expires_at <= $checked",
        }
    }
}

async fn fetch<T: SurrealValue>(query: Query<'_, Client>, index: usize) -> ResultInTx<T>
where
    usize: surrealdb::opt::QueryResult<T>,
{
    Ok(query.await?.check()?.take(index)?)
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

async fn create(tx: &Tx, id: RecordId, fields: Object) -> ResultInTx<()> {
    let rows: Vec<RecordId> = fetch(
        tx.query("CREATE $target CONTENT $fields RETURN VALUE id")
            .bind(("target", id.clone()))
            .bind(("fields", fields)),
        0,
    )
    .await?;
    if rows.as_slice() != std::slice::from_ref(&id) {
        return Err(JobError::StoreUnavailable.into());
    }
    Ok(())
}

async fn enqueue_job(tx: &Tx, job: &NewJob) -> ResultInTx<Deduplication<JobId>> {
    let key = job.idempotency_key().map(|key| {
        RecordId::new(
            "mira_job_enqueue",
            Array::from(vec![kind(job.definition().key()), key.as_str().to_owned()]),
        )
    });
    if let Some(key) = &key {
        let existing: Option<RecordId> = fetch(
            tx.query("SELECT VALUE job FROM ONLY $key")
                .bind(("key", key.clone())),
            0,
        )
        .await?;
        if let Some(existing) = existing {
            let payload: Option<Bytes> = fetch(
                tx.query("SELECT VALUE payload FROM ONLY $job")
                    .bind(("job", existing.clone())),
                0,
            )
            .await?;
            let payload = payload.ok_or(JobError::StoreUnavailable)?;
            return if payload.as_ref() == job.payload().as_ref() {
                Ok(Deduplication::Existing(job_id(&existing)?))
            } else {
                Err(JobError::IdempotencyConflict.into())
            };
        }
    }

    let sequence: Vec<i64> = fetch(
        tx.query(
            "UPDATE mira_job_sequence:jobs SET current += 1
         WHERE current >= 0 AND current < 9223372036854775807 RETURN VALUE current",
        ),
        0,
    )
    .await?;
    let [allocated] = sequence.as_slice() else {
        return Err(JobError::StoreUnavailable.into());
    };
    let id = db_id(JobId(*allocated as u64))?;
    let job_id = job_id(&id)?;
    create(
        tx,
        id.clone(),
        object! {
            kind: kind(job.definition().key()),
            definition: Definition::encode(job.definition()),
            payload: Bytes::from(job.payload().to_vec()),
            progress: Progress::encode(&JobRecord::from_request(job_id, job))?,
            revision: 0_i64,
        },
    )
    .await?;
    if let Some(key) = key {
        create(tx, key, object! { job: id }).await?;
    }
    Ok(Deduplication::Inserted(job_id))
}

impl JobStore for SurrealJobStore {
    async fn enqueue(&self, job: NewJob) -> Result<Deduplication<JobId>, JobError> {
        self.retry(|| async {
            let tx = self.db.clone().begin().await?;
            match enqueue_job(&tx, &job).await {
                Ok(value) => {
                    tx.commit().await?;
                    Ok(value)
                }
                Err(error) => {
                    // SDK also rolls back if the timeout drops the transaction.
                    tx.cancel().await?;
                    Err(error)
                }
            }
        })
        .await
    }

    async fn claim_next(&self, supported: &[JobKey]) -> Result<Option<ClaimedJob>, JobError> {
        if supported.is_empty() {
            return Ok(None);
        }
        let kinds: Vec<_> = supported.iter().map(kind).collect();
        self.retry(|| async {
            let now = self.clock().await?;
            let rows: Vec<Row> = fetch(self.db.query(
                "SELECT * FROM mira_job WHERE kind IN $kinds AND
                 (progress.state = 'queued' OR (progress.state = 'retry_scheduled' AND progress.ready_at <= $now))
                 ORDER BY id LIMIT 1"
            ).bind(("kinds", kinds.clone())).bind(("now", now)), 0).await?;
            let Some(row) = rows.into_iter().next() else { return Ok(None); };
            let mut row = row.decode(true)?;
            let claimed = row.record.claim(now.into_inner().into())?.ok_or(JobError::StoreUnavailable)?;
            self.write(&row, now, Guard::Claim, None).await?;
            Ok(Some(claimed))
        }).await
    }

    async fn heartbeat(&self, fence: AttemptFence) -> Result<Heartbeat, JobError> {
        self.retry(|| async {
            let mut row = self.read_fenced(fence).await?;
            let now = self.clock().await?;
            let guard = Guard::live(&row.record)?;
            let heartbeat = row.record.heartbeat(fence, now.into_inner().into())?;
            if matches!(heartbeat, Heartbeat::Renewed { .. }) {
                self.write(&row, now, guard, None).await?;
            }
            Ok(heartbeat)
        })
        .await
    }

    async fn reclaim_expired(&self, limit: usize) -> Result<usize, JobError> {
        timeout(self.operation_timeout, async {
            let mut count = 0;
            while count < limit.min(MAX_RECOVERY_BATCH) && self.reclaim_one().await? {
                count += 1;
            }
            Ok(count)
        })
        .await
        .map_err(|_| JobError::StoreTimeout)?
    }

    async fn complete(&self, fence: AttemptFence) -> Result<(), JobError> {
        self.fenced(fence, move |job, now| job.complete(fence, now))
            .await
    }

    async fn schedule_retry(&self, fence: AttemptFence) -> Result<JobState, JobError> {
        self.fenced(fence, move |job, now| job.schedule_retry(fence, now))
            .await
    }

    async fn fail(&self, fence: AttemptFence, failure: Failure) -> Result<(), JobError> {
        self.fenced(fence, move |job, now| job.fail(fence, now, failure))
            .await
    }

    async fn cancel(&self, fence: AttemptFence) -> Result<(), JobError> {
        self.fenced(fence, move |job, now| job.cancel(fence, now))
            .await
    }

    async fn request_cancel(&self, job: JobId) -> Result<JobState, JobError> {
        self.retry(|| async {
            let mut row = self
                .read_job(db_id(job)?)
                .await?
                .ok_or(JobError::NotFound)?;
            let now = self.clock().await?;
            let state = row.record.request_cancel()?;
            self.write(&row, now, Guard::None, None).await?;
            Ok(state)
        })
        .await
    }

    async fn redrive(&self, authorization: AuthorizedRedrive) -> Result<RedriveAudit, JobError> {
        self.retry(|| async {
            let id = db_id(authorization.job().id).map_err(|_| JobError::RedriveDenied)?;
            let mut row = self
                .read_job(id.clone())
                .await?
                .ok_or(JobError::RedriveDenied)?;
            if row.workflow_owned {
                return Err(JobError::RedriveDenied.into());
            }
            let now = self.clock().await?;
            let audit = row
                .record
                .redrive(&authorization, now.into_inner().into())?;
            let audit_id = RecordId::new(
                "mira_job_redrive",
                Array::from(vec![
                    audit.job.id.0.to_string(),
                    audit.job.attempt.to_string(),
                ]),
            );
            let entry = object! {
                job: id,
                attempt: audit.job.attempt,
                attempt_limit: audit.attempt_limit,
                actor: audit.request.actor(),
                reason: audit.request.reason(),
                requeued_at: now,
            };
            self.write(&row, now, Guard::None, Some((audit_id, entry)))
                .await?;
            Ok(audit)
        })
        .await
    }

    async fn stage_effect(
        &self,
        fence: AttemptFence,
        effect: OutboxEffect,
    ) -> Result<Deduplication<()>, JobError> {
        self.retry(|| async {
            let row = self.read_fenced(fence).await?;
            let now = self.clock().await?;
            row.record.check_running(fence, now.into_inner().into())?;
            let guard = Guard::live(&row.record)?;
            let id = RecordId::new(
                "mira_job_effect",
                Array::from(vec![
                    fence.job_id.0.to_string(),
                    effect.key().as_str().to_owned(),
                ]),
            );
            let existing: Option<Bytes> = fetch(
                self.db
                    .query("SELECT VALUE payload FROM ONLY $effect")
                    .bind(("effect", id.clone())),
                0,
            )
            .await?;
            let insert = match existing {
                Some(bytes) if bytes.as_ref() == effect.payload() => None,
                Some(_) => return Err(JobError::IdempotencyConflict.into()),
                None => Some((
                    id,
                    object! {
                        job: db_id(fence.job_id)?,
                        effect_key: effect.key().as_str(),
                        payload: Bytes::from(effect.payload().to_vec()),
                    },
                )),
            };
            let result = if insert.is_some() {
                Deduplication::Inserted(())
            } else {
                Deduplication::Existing(())
            };
            self.write(&row, now, guard, insert).await?;
            Ok(result)
        })
        .await
    }
}
