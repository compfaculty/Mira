use crate::{
    AttemptFence, AuthorizedRedrive, ClaimedJob, FailedJob, Failure, Heartbeat, JobDefinition,
    JobError, JobId, NewJob, RedriveAudit,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[cfg(feature = "surrealdb")]
pub mod surreal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    RetryScheduled,
    CancelRequested,
    Cancelled,
    Succeeded,
    Failed,
}

#[derive(Clone, Copy)]
struct Lease {
    expires_at: SystemTime,
    deadline_at: SystemTime,
}

enum State {
    Queued,
    Running(Lease),
    RetryScheduled(SystemTime),
    CancelRequested(Lease),
    Cancelled,
    Succeeded,
    Failed(Failure),
}

/// Reference state machine for store implementations. Call mutations inside
/// the same atomic operation that reads the record and its authoritative time.
pub struct JobRecord {
    id: JobId,
    definition: JobDefinition,
    payload: Arc<[u8]>,
    state: State,
    attempt: u32,
    budget_start: u32,
    attempt_limit: u32,
}

impl JobRecord {
    pub fn new(id: JobId, job: NewJob) -> Self {
        Self::from_request(id, &job)
    }

    fn from_request(id: JobId, job: &NewJob) -> Self {
        Self {
            id,
            definition: job.definition().clone(),
            payload: job.payload().clone(),
            state: State::Queued,
            attempt: 0,
            budget_start: 0,
            attempt_limit: job.definition().retry().max_attempts(),
        }
    }

    pub fn definition(&self) -> &JobDefinition {
        &self.definition
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub fn state(&self) -> JobState {
        match self.state {
            State::Queued => JobState::Queued,
            State::Running(_) => JobState::Running,
            State::RetryScheduled(_) => JobState::RetryScheduled,
            State::CancelRequested(_) => JobState::CancelRequested,
            State::Cancelled => JobState::Cancelled,
            State::Succeeded => JobState::Succeeded,
            State::Failed(_) => JobState::Failed,
        }
    }

    pub fn retry_at(&self) -> Option<SystemTime> {
        match self.state {
            State::RetryScheduled(at) => Some(at),
            _ => None,
        }
    }

    pub fn failure(&self) -> Option<Failure> {
        match self.state {
            State::Failed(failure) => Some(failure),
            _ => None,
        }
    }

    pub fn failed_job(&self) -> Option<FailedJob> {
        self.failure().map(|_| FailedJob {
            id: self.id,
            key: self.definition.key().clone(),
            attempt: self.attempt,
        })
    }

    pub fn claim(&mut self, now: SystemTime) -> Result<Option<ClaimedJob>, JobError> {
        match self.state {
            State::Queued => {}
            State::RetryScheduled(ready) if ready <= now => {}
            _ => return Ok(None),
        }
        let attempt = self
            .attempt
            .checked_add(1)
            .filter(|&attempt| attempt <= self.attempt_limit)
            .ok_or(JobError::LimitExceeded)?;
        let policy = self.definition.lease();
        let lease = Lease {
            expires_at: add_time(now, policy.duration())?,
            deadline_at: add_time(now, policy.execution_deadline())?,
        };
        self.attempt = attempt;
        self.state = State::Running(lease);
        Ok(Some(ClaimedJob {
            fence: AttemptFence {
                job_id: self.id,
                attempt,
            },
            definition: self.definition.clone(),
            payload: self.payload.clone(),
            lease_expires_at: lease.expires_at,
            deadline_at: lease.deadline_at,
        }))
    }

    pub fn heartbeat(
        &mut self,
        fence: AttemptFence,
        now: SystemTime,
    ) -> Result<Heartbeat, JobError> {
        let (lease, cancelled) = self.check_live(fence, now)?;
        if cancelled {
            return Ok(Heartbeat::CancelRequested {
                valid_for: lease
                    .expires_at
                    .duration_since(now)
                    .map_err(|_| JobError::StaleAttempt)?,
            });
        }
        let remaining = lease
            .deadline_at
            .duration_since(now)
            .map_err(|_| JobError::StaleAttempt)?;
        let duration = self.definition.lease().duration().min(remaining);
        self.state = State::Running(Lease {
            expires_at: add_time(now, duration)?,
            ..lease
        });
        Ok(Heartbeat::Renewed {
            valid_for: duration,
        })
    }

    pub fn reclaim_expired(&mut self, now: SystemTime) -> Result<bool, JobError> {
        self.state = match self.state {
            State::Running(lease) if lease.expired(now) => {
                self.retry_or_fail(now, Failure::LeaseExpired)?
            }
            State::CancelRequested(lease) if lease.expired(now) => State::Cancelled,
            _ => return Ok(false),
        };
        Ok(true)
    }

    pub fn complete(&mut self, fence: AttemptFence, now: SystemTime) -> Result<(), JobError> {
        self.check_running(fence, now)?;
        self.state = State::Succeeded;
        Ok(())
    }

    pub fn schedule_retry(
        &mut self,
        fence: AttemptFence,
        now: SystemTime,
    ) -> Result<JobState, JobError> {
        self.check_running(fence, now)?;
        self.state = self.retry_or_fail(now, Failure::RetryExhausted)?;
        Ok(self.state())
    }

    pub fn fail(
        &mut self,
        fence: AttemptFence,
        now: SystemTime,
        failure: Failure,
    ) -> Result<(), JobError> {
        self.check_running(fence, now)?;
        self.state = State::Failed(failure);
        Ok(())
    }

    pub fn cancel(&mut self, fence: AttemptFence, now: SystemTime) -> Result<(), JobError> {
        let (_, cancelled) = self.check_live(fence, now)?;
        if !cancelled {
            return Err(JobError::InvalidState);
        }
        self.state = State::Cancelled;
        Ok(())
    }

    pub fn request_cancel(&mut self) -> Result<JobState, JobError> {
        self.state = match self.state {
            State::Queued | State::RetryScheduled(_) => State::Cancelled,
            State::Running(lease) | State::CancelRequested(lease) => State::CancelRequested(lease),
            State::Cancelled | State::Succeeded | State::Failed(_) => {
                return Err(JobError::InvalidState);
            }
        };
        Ok(self.state())
    }

    pub fn redrive(
        &mut self,
        authorization: &AuthorizedRedrive,
        now: SystemTime,
    ) -> Result<RedriveAudit, JobError> {
        if self.failed_job().as_ref() != Some(authorization.job()) {
            return Err(JobError::RedriveDenied);
        }
        let attempt_limit = self
            .attempt
            .checked_add(self.definition.retry().max_attempts())
            .ok_or(JobError::LimitExceeded)?;
        let audit = RedriveAudit {
            job: authorization.job().clone(),
            request: authorization.request().clone(),
            requeued_at: now,
            attempt_limit,
        };
        self.state = State::Queued;
        self.budget_start = self.attempt;
        self.attempt_limit = attempt_limit;
        Ok(audit)
    }

    /// Use this guard in the same transaction as an outbox insert.
    pub fn check_running(&self, fence: AttemptFence, now: SystemTime) -> Result<(), JobError> {
        let (_, cancelled) = self.check_live(fence, now)?;
        if cancelled {
            return Err(JobError::CancelRequested);
        }
        Ok(())
    }

    fn check_live(&self, fence: AttemptFence, now: SystemTime) -> Result<(Lease, bool), JobError> {
        if fence.job_id != self.id || fence.attempt != self.attempt {
            return Err(JobError::StaleAttempt);
        }
        let (lease, cancelled) = match self.state {
            State::Running(lease) => (lease, false),
            State::CancelRequested(lease) => (lease, true),
            _ => return Err(JobError::StaleAttempt),
        };
        if lease.expired(now) {
            return Err(JobError::StaleAttempt);
        }
        Ok((lease, cancelled))
    }

    fn retry_or_fail(&self, now: SystemTime, exhausted: Failure) -> Result<State, JobError> {
        if self.attempt >= self.attempt_limit {
            return Ok(State::Failed(exhausted));
        }
        let delay = self.definition.retry().backoff(
            self.id.0,
            self.attempt,
            self.attempt - self.budget_start,
        );
        Ok(State::RetryScheduled(add_time(now, delay)?))
    }
}

impl Lease {
    fn expired(self, now: SystemTime) -> bool {
        now >= self.expires_at || now >= self.deadline_at
    }
}

fn add_time(now: SystemTime, duration: Duration) -> Result<SystemTime, JobError> {
    now.checked_add(duration).ok_or(JobError::LimitExceeded)
}
