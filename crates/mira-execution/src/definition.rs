use crate::{JobContext, JobError};
use std::collections::{BTreeMap, btree_map::Entry};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

pub const MAX_PAYLOAD_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_POLICY_DURATION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobName(Box<str>);

impl JobName {
    /// A lowercase ASCII letter followed by up to 63 letters, digits, dots,
    /// hyphens or underscores.
    pub fn new(name: &str) -> Result<Self, JobError> {
        if name.len() > 64
            || !name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            || !name.bytes().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'_')
            })
        {
            return Err(JobError::InvalidName);
        }
        Ok(Self(name.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobKey {
    name: JobName,
    version: u32,
}

impl JobKey {
    pub fn new(name: JobName, version: u32) -> Result<Self, JobError> {
        if version == 0 {
            return Err(JobError::InvalidVersion);
        }
        Ok(Self { name, version })
    }

    pub fn name(&self) -> &JobName {
        &self.name
    }

    pub fn version(&self) -> u32 {
        self.version
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    max_attempts: u32,
    base_backoff: Duration,
    max_backoff: Duration,
    max_jitter: Duration,
    jitter_seed: u64,
}

impl RetryPolicy {
    pub fn new(
        max_attempts: u32,
        base_backoff: Duration,
        max_backoff: Duration,
        max_jitter: Duration,
        jitter_seed: u64,
    ) -> Result<Self, JobError> {
        if max_attempts == 0
            || base_backoff.is_zero()
            || base_backoff > max_backoff
            || max_backoff > MAX_POLICY_DURATION
            || max_jitter > max_backoff
        {
            return Err(JobError::InvalidPolicy);
        }
        Ok(Self {
            max_attempts,
            base_backoff,
            max_backoff,
            max_jitter,
            jitter_seed,
        })
    }

    pub fn max_attempts(self) -> u32 {
        self.max_attempts
    }

    pub fn base_backoff(self) -> Duration {
        self.base_backoff
    }

    pub fn max_backoff(self) -> Duration {
        self.max_backoff
    }

    pub fn max_jitter(self) -> Duration {
        self.max_jitter
    }

    pub fn jitter_seed(self) -> u64 {
        self.jitter_seed
    }

    /// Exponential delay with deterministic additive jitter. The attempt is
    /// one-based within a budget. The lifetime attempt also varies the jitter.
    pub fn backoff(self, job_id: u64, attempt: u32, budget_attempt: u32) -> Duration {
        let exponent = budget_attempt.saturating_sub(1);
        let base = self.base_backoff.as_nanos() << exponent.min(50);
        let cap = self.max_backoff.as_nanos();
        let spread = self.max_jitter.as_nanos().min(cap.saturating_sub(base));
        // This permutation is for scheduling jitter, never for credentials.
        let mut sample = (self.jitter_seed ^ job_id ^ u64::from(attempt).rotate_left(32))
            .wrapping_add(0x9e37_79b9_7f4a_7c15);
        sample = (sample ^ (sample >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        sample = (sample ^ (sample >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let jitter = u128::from(sample ^ (sample >> 31)) % (spread + 1);
        // The validated seven-day cap fits in u64 nanoseconds.
        Duration::from_nanos((base.min(cap) + jitter) as u64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeasePolicy {
    duration: Duration,
    heartbeat_interval: Duration,
    execution_deadline: Duration,
}

impl LeasePolicy {
    pub fn new(
        duration: Duration,
        heartbeat_interval: Duration,
        execution_deadline: Duration,
    ) -> Result<Self, JobError> {
        if heartbeat_interval.is_zero()
            || heartbeat_interval >= duration
            || duration > execution_deadline
            || execution_deadline > MAX_POLICY_DURATION
        {
            return Err(JobError::InvalidPolicy);
        }
        Ok(Self {
            duration,
            heartbeat_interval,
            execution_deadline,
        })
    }

    pub fn duration(self) -> Duration {
        self.duration
    }

    pub fn heartbeat_interval(self) -> Duration {
        self.heartbeat_interval
    }

    pub fn execution_deadline(self) -> Duration {
        self.execution_deadline
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobDefinition {
    key: JobKey,
    max_payload_bytes: usize,
    retry: RetryPolicy,
    lease: LeasePolicy,
}

impl JobDefinition {
    pub fn new(
        key: JobKey,
        max_payload_bytes: usize,
        retry: RetryPolicy,
        lease: LeasePolicy,
    ) -> Result<Self, JobError> {
        if max_payload_bytes > MAX_PAYLOAD_BYTES {
            return Err(JobError::InvalidPolicy);
        }
        Ok(Self {
            key,
            max_payload_bytes,
            retry,
            lease,
        })
    }

    pub fn key(&self) -> &JobKey {
        &self.key
    }

    pub fn max_payload_bytes(&self) -> usize {
        self.max_payload_bytes
    }

    pub fn retry(&self) -> RetryPolicy {
        self.retry
    }

    pub fn lease(&self) -> LeasePolicy {
        self.lease
    }

    pub(crate) fn check_payload(&self, bytes: &[u8]) -> Result<(), JobError> {
        if bytes.len() > self.max_payload_bytes {
            return Err(JobError::PayloadTooLarge);
        }
        Ok(())
    }
}

/// A decoder and handler for one registered job version.
///
/// Handlers must yield cooperatively and keep work in the handler future.
/// Durable results can be staged as effects or written with an application
/// transaction. The worker records completion status.
pub trait Job: Send + Sync + 'static {
    type Input: Send;

    fn decode(&self, payload: &[u8]) -> Result<Self::Input, InvalidPayload>;

    fn run(
        &self,
        context: JobContext,
        input: Self::Input,
    ) -> impl Future<Output = Result<(), HandlerError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidPayload;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandlerError {
    Retryable,
    Permanent,
}

pub(crate) enum DispatchOutcome {
    Success,
    Retry,
    Fail(crate::Failure),
}

type DispatchFuture<'a> = Pin<Box<dyn Future<Output = DispatchOutcome> + Send + 'a>>;
type Dispatch = dyn for<'a> Fn(JobContext, &'a [u8]) -> DispatchFuture<'a> + Send + Sync;

struct RegisteredJob {
    definition: JobDefinition,
    dispatch: Box<Dispatch>,
}

#[derive(Default)]
pub struct JobRegistry {
    jobs: BTreeMap<JobKey, RegisteredJob>,
}

impl JobRegistry {
    pub fn register<J: Job>(&mut self, definition: JobDefinition, job: J) -> Result<(), JobError> {
        match self.jobs.entry(definition.key.clone()) {
            Entry::Occupied(_) => Err(JobError::DuplicateJob),
            Entry::Vacant(entry) => {
                let job = std::sync::Arc::new(job);
                entry.insert(RegisteredJob {
                    definition,
                    dispatch: Box::new(move |context, payload| {
                        let job = job.clone();
                        Box::pin(async move {
                            let Ok(input) = job.decode(payload) else {
                                return DispatchOutcome::Fail(crate::Failure::InvalidPayload);
                            };
                            match job.run(context, input).await {
                                Ok(()) => DispatchOutcome::Success,
                                Err(HandlerError::Retryable) => DispatchOutcome::Retry,
                                Err(HandlerError::Permanent) => {
                                    DispatchOutcome::Fail(crate::Failure::Handler)
                                }
                            }
                        })
                    }),
                });
                Ok(())
            }
        }
    }

    pub fn definition(&self, key: &JobKey) -> Result<&JobDefinition, JobError> {
        self.jobs
            .get(key)
            .map(|job| &job.definition)
            .ok_or(JobError::UnknownJob)
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &JobKey> {
        self.jobs.keys()
    }

    pub(crate) async fn dispatch(
        &self,
        key: &JobKey,
        context: JobContext,
        payload: &[u8],
    ) -> DispatchOutcome {
        let Some(job) = self.jobs.get(key) else {
            return DispatchOutcome::Fail(crate::Failure::UnknownJob);
        };
        if job.definition.check_payload(payload).is_err() {
            return DispatchOutcome::Fail(crate::Failure::InvalidPayload);
        }
        (job.dispatch)(context, payload).await
    }
}
