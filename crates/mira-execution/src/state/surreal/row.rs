use super::super::{JobRecord, Lease, State};
use super::VersionedJob;
use crate::{Failure, JobDefinition, JobError, JobId, JobKey, JobName, LeasePolicy, RetryPolicy};
use std::time::{Duration, SystemTime};
use surrealdb::types::{Bytes, Datetime, RecordId, RecordIdKey, SurrealValue};

pub(super) const JOB: &str = "mira_job";

pub(super) fn db_id(job: JobId) -> Result<RecordId, JobError> {
    let id = i64::try_from(job.0).map_err(|_| JobError::NotFound)?;
    Ok(RecordId::new(JOB, id))
}

pub(super) fn job_id(id: &RecordId) -> Result<JobId, JobError> {
    match id.key {
        RecordIdKey::Number(n) if n > 0 && id.table.as_str() == JOB => Ok(JobId(n as u64)),
        _ => Err(JobError::StoreUnavailable),
    }
}

pub(super) fn kind(key: &JobKey) -> String {
    format!("{}:{}", key.name().as_str(), key.version())
}

pub(super) fn datetime(value: SystemTime) -> Result<Datetime, JobError> {
    let since_epoch = value
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| JobError::LimitExceeded)?;
    let seconds = i64::try_from(since_epoch.as_secs()).map_err(|_| JobError::LimitExceeded)?;
    Datetime::from_timestamp(seconds, since_epoch.subsec_nanos()).ok_or(JobError::LimitExceeded)
}

#[derive(Clone, PartialEq, Eq, SurrealValue)]
#[surreal(crate = "surrealdb::types")]
pub(super) struct Definition {
    name: String,
    version: u32,
    max_payload: u32,
    max_attempts: u32,
    base_ns: u64,
    cap_ns: u64,
    jitter_ns: u64,
    seed: String,
    lease_ns: u64,
    heartbeat_ns: u64,
    deadline_ns: u64,
}

impl Definition {
    pub(super) fn encode(definition: &JobDefinition) -> Self {
        let retry = definition.retry();
        let lease = definition.lease();
        // The core limits payloads to 1 MiB and policy durations to seven days.
        Self {
            name: definition.key().name().as_str().to_owned(),
            version: definition.key().version(),
            max_payload: definition.max_payload_bytes() as u32,
            max_attempts: retry.max_attempts(),
            base_ns: retry.base_backoff().as_nanos() as u64,
            cap_ns: retry.max_backoff().as_nanos() as u64,
            jitter_ns: retry.max_jitter().as_nanos() as u64,
            seed: retry.jitter_seed().to_string(),
            lease_ns: lease.duration().as_nanos() as u64,
            heartbeat_ns: lease.heartbeat_interval().as_nanos() as u64,
            deadline_ns: lease.execution_deadline().as_nanos() as u64,
        }
    }

    pub(super) fn decode(&self) -> Result<JobDefinition, JobError> {
        let key = JobKey::new(JobName::new(&self.name)?, self.version)?;
        let retry = RetryPolicy::new(
            self.max_attempts,
            Duration::from_nanos(self.base_ns),
            Duration::from_nanos(self.cap_ns),
            Duration::from_nanos(self.jitter_ns),
            self.seed.parse().map_err(|_| JobError::StoreUnavailable)?,
        )?;
        let lease = LeasePolicy::new(
            Duration::from_nanos(self.lease_ns),
            Duration::from_nanos(self.heartbeat_ns),
            Duration::from_nanos(self.deadline_ns),
        )?;
        JobDefinition::new(key, self.max_payload as usize, retry, lease)
    }
}

fn encode_failure(failure: Failure) -> &'static str {
    match failure {
        Failure::Handler => "handler",
        Failure::HandlerPanicked => "handler_panicked",
        Failure::InvalidPayload => "invalid_payload",
        Failure::UnknownJob => "unknown_job",
        Failure::RetryExhausted => "retry_exhausted",
        Failure::LeaseExpired => "lease_expired",
    }
}

fn decode_failure(code: &str) -> Result<Failure, JobError> {
    match code {
        "handler" => Ok(Failure::Handler),
        "handler_panicked" => Ok(Failure::HandlerPanicked),
        "invalid_payload" => Ok(Failure::InvalidPayload),
        "unknown_job" => Ok(Failure::UnknownJob),
        "retry_exhausted" => Ok(Failure::RetryExhausted),
        "lease_expired" => Ok(Failure::LeaseExpired),
        _ => Err(JobError::StoreUnavailable),
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
pub(super) struct Progress {
    state: String,
    attempt: u32,
    budget_start: u32,
    attempt_limit: u32,
    ready_at: Option<Datetime>,
    expires_at: Option<Datetime>,
    deadline_at: Option<Datetime>,
    failure: Option<String>,
}

impl Progress {
    pub(super) fn encode(record: &JobRecord) -> Result<Self, JobError> {
        let mut row = Self {
            state: String::new(),
            attempt: record.attempt,
            budget_start: record.budget_start,
            attempt_limit: record.attempt_limit,
            ready_at: None,
            expires_at: None,
            deadline_at: None,
            failure: None,
        };
        row.state = match record.state {
            State::Queued => "queued",
            State::Running(lease) | State::CancelRequested(lease) => {
                row.expires_at = Some(datetime(lease.expires_at)?);
                row.deadline_at = Some(datetime(lease.deadline_at)?);
                if matches!(record.state, State::Running(_)) {
                    "running"
                } else {
                    "cancel_requested"
                }
            }
            State::RetryScheduled(due) => {
                row.ready_at = Some(datetime(due)?);
                "retry_scheduled"
            }
            State::Cancelled => "cancelled",
            State::Succeeded => "succeeded",
            State::Failed(failure) => {
                row.failure = Some(encode_failure(failure).to_owned());
                "failed"
            }
        }
        .to_owned();
        Ok(row)
    }

    fn decode(self) -> Result<State, JobError> {
        Ok(
            match (
                self.state.as_str(),
                self.ready_at,
                self.expires_at,
                self.deadline_at,
                self.failure.as_deref(),
            ) {
                ("queued", None, None, None, None) => State::Queued,
                (
                    phase @ ("running" | "cancel_requested"),
                    None,
                    Some(expiry),
                    Some(deadline),
                    None,
                ) if expiry <= deadline => {
                    let lease = Lease {
                        expires_at: expiry.into_inner().into(),
                        deadline_at: deadline.into_inner().into(),
                    };
                    if matches!(phase, "running") {
                        State::Running(lease)
                    } else {
                        State::CancelRequested(lease)
                    }
                }
                ("retry_scheduled", Some(due), None, None, None) => {
                    State::RetryScheduled(due.into_inner().into())
                }
                ("cancelled", None, None, None, None) => State::Cancelled,
                ("succeeded", None, None, None, None) => State::Succeeded,
                ("failed", None, None, None, Some(code)) => State::Failed(decode_failure(code)?),
                _ => return Err(JobError::StoreUnavailable),
            },
        )
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
pub(super) struct Row {
    id: RecordId,
    definition: Definition,
    payload: Option<Bytes>,
    progress: Progress,
    revision: i64,
    workflow_owned: Option<bool>,
}

impl Row {
    pub(super) fn decode(self, include_payload: bool) -> Result<VersionedJob, JobError> {
        let id = job_id(&self.id)?;
        let definition = self
            .definition
            .decode()
            .map_err(|_| JobError::StoreUnavailable)?;
        let payload = if include_payload {
            let bytes = self.payload.ok_or(JobError::StoreUnavailable)?;
            definition
                .check_payload(&bytes)
                .map_err(|_| JobError::StoreUnavailable)?;
            bytes.to_vec().into()
        } else {
            Default::default()
        };
        let Progress {
            attempt,
            budget_start,
            attempt_limit,
            ..
        } = self.progress;
        let state = self.progress.decode()?;
        let eligible = matches!(state, State::Queued | State::RetryScheduled(_));
        if budget_start > attempt
            || attempt > attempt_limit
            || budget_start.checked_add(definition.retry().max_attempts()) != Some(attempt_limit)
            || (eligible && attempt == attempt_limit)
            || (attempt == 0 && !matches!(state, State::Queued | State::Cancelled))
        {
            return Err(JobError::StoreUnavailable);
        }
        Ok(VersionedJob {
            revision: self.revision,
            workflow_owned: self.workflow_owned.unwrap_or(false),
            record: JobRecord {
                id,
                definition,
                payload,
                state,
                attempt,
                budget_start,
                attempt_limit,
            },
        })
    }
}
