use crate::{JobDefinition, JobError, JobKey, JobRegistry, JobState, MAX_PAYLOAD_BYTES};
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub u64);

/// Ownership in the trusted worker/store boundary. An adapter must never reuse
/// a job ID or reset its lifetime attempt counter, including during redrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptFence {
    pub job_id: JobId,
    pub attempt: u32,
}

/// A successful atomic claim. Only trusted store adapters construct this view.
pub struct ClaimedJob {
    pub fence: AttemptFence,
    pub definition: JobDefinition,
    pub payload: Arc<[u8]>,
    pub lease_expires_at: SystemTime,
    pub deadline_at: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heartbeat {
    Renewed { valid_for: Duration },
    CancelRequested { valid_for: Duration },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Handler,
    HandlerPanicked,
    InvalidPayload,
    UnknownJob,
    RetryExhausted,
    LeaseExpired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deduplication<T> {
    Inserted(T),
    Existing(T),
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnqueueKey(Box<str>);

impl EnqueueKey {
    pub fn new(key: &str) -> Result<Self, JobError> {
        if key.is_empty() || key.len() > 128 || !key.bytes().all(|c| c.is_ascii_graphic()) {
            return Err(JobError::InvalidKey);
        }
        Ok(Self(key.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Scope enqueue keys to the versioned definition in this store. Applications
/// sharing a store across tenants must include their authorized scope in the key.
pub struct NewJob {
    definition: JobDefinition,
    payload: Arc<[u8]>,
    idempotency_key: Option<EnqueueKey>,
}

impl NewJob {
    pub fn new(
        registry: &JobRegistry,
        key: &JobKey,
        payload: Vec<u8>,
        idempotency_key: Option<EnqueueKey>,
    ) -> Result<Self, JobError> {
        Self::from_definition(registry.definition(key)?.clone(), payload, idempotency_key)
    }

    pub(crate) fn from_definition(
        definition: JobDefinition,
        payload: Vec<u8>,
        idempotency_key: Option<EnqueueKey>,
    ) -> Result<Self, JobError> {
        definition.check_payload(&payload)?;
        Ok(Self {
            definition,
            payload: payload.into(),
            idempotency_key,
        })
    }

    pub fn definition(&self) -> &JobDefinition {
        &self.definition
    }

    pub fn payload(&self) -> &Arc<[u8]> {
        &self.payload
    }

    pub fn idempotency_key(&self) -> Option<&EnqueueKey> {
        self.idempotency_key.as_ref()
    }
}

/// A logical effect name within one job, stable across attempts and redrives.
/// Use distinct, deterministic names for separate effects within the same job.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EffectIdempotencyKey(EnqueueKey);

impl EffectIdempotencyKey {
    pub fn new(key: &str) -> Result<Self, JobError> {
        EnqueueKey::new(key).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

pub struct OutboxEffect {
    key: EffectIdempotencyKey,
    payload: Vec<u8>,
}

impl OutboxEffect {
    pub fn new(key: EffectIdempotencyKey, payload: Vec<u8>) -> Result<Self, JobError> {
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(JobError::PayloadTooLarge);
        }
        Ok(Self { key, payload })
    }

    pub fn key(&self) -> &EffectIdempotencyKey {
        &self.key
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// Storage operations act on a trusted boundary. User-facing authorization and
/// tenant scoping belong in the caller. Each operation must be atomic with
/// respect to conflicting operations and evaluate guards with store-side time.
/// An interrupted write may already have committed. Time must not move back
/// across operations in a way that resurrects a lease. Keep fences and redrive
/// authorizations within their originating store.
///
/// An expired lease, wrong job/attempt, or inactive state yields
/// [JobError::StaleAttempt]. A live matching fence in CancelRequested yields
/// [JobError::CancelRequested] from complete, retry, fail and effect staging.
/// Only cancel or expiry recovery can settle that state. Cancellation preserves
/// already committed outbox entries.
pub trait JobStore: Send + Sync + 'static {
    /// Deduplicates by (job key, enqueue key) for the retained job lifetime.
    /// An identical payload returns its existing ID in any state. Different
    /// bytes for the same key return [JobError::IdempotencyConflict].
    fn enqueue(
        &self,
        job: NewJob,
    ) -> impl Future<Output = Result<Deduplication<JobId>, JobError>> + Send;

    /// Claims at most one eligible job with a supported key, advancing the
    /// attempt and persisting the lease in the same operation.
    fn claim_next(
        &self,
        supported: &[JobKey],
    ) -> impl Future<Output = Result<Option<ClaimedJob>, JobError>> + Send;

    /// Renews only a live Running lease. A live CancelRequested lease returns
    /// a cancellation signal without extending the lease. Return the remaining
    /// duration measured at the operation's store-side timestamp.
    fn heartbeat(
        &self,
        attempt: AttemptFence,
    ) -> impl Future<Output = Result<Heartbeat, JobError>> + Send;

    /// Reclaims at most limit expired leases. CancelRequested becomes
    /// Cancelled. Running retries with backoff or becomes Failed.
    fn reclaim_expired(&self, limit: usize)
    -> impl Future<Output = Result<usize, JobError>> + Send;

    fn complete(&self, attempt: AttemptFence) -> impl Future<Output = Result<(), JobError>> + Send;

    /// Uses the job's retry policy and may exhaust the budget into Failed.
    fn schedule_retry(
        &self,
        attempt: AttemptFence,
    ) -> impl Future<Output = Result<JobState, JobError>> + Send;

    fn fail(
        &self,
        attempt: AttemptFence,
        failure: Failure,
    ) -> impl Future<Output = Result<(), JobError>> + Send;

    fn cancel(&self, attempt: AttemptFence) -> impl Future<Output = Result<(), JobError>> + Send;

    fn request_cancel(
        &self,
        job_id: JobId,
    ) -> impl Future<Output = Result<JobState, JobError>> + Send;

    /// Must persist the redrive audit record atomically with requeueing.
    fn redrive(
        &self,
        redrive: AuthorizedRedrive,
    ) -> impl Future<Output = Result<RedriveAudit, JobError>> + Send;

    /// In one operation, verify a live Running fence and insert an outbox
    /// entry unique on (job ID, effect key). Identical bytes return Existing.
    /// Different bytes return IdempotencyConflict. Retain deduplication across
    /// attempts and redrives even after the outbox entry has been delivered.
    fn stage_effect(
        &self,
        attempt: AttemptFence,
        effect: OutboxEffect,
    ) -> impl Future<Output = Result<Deduplication<()>, JobError>> + Send;
}

/// A dead-letter snapshot read by a trusted store adapter for authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedJob {
    pub id: JobId,
    pub key: JobKey,
    pub attempt: u32,
}

#[derive(Clone)]
pub struct RedriveRequest {
    actor: Box<str>,
    reason: Box<str>,
}

impl RedriveRequest {
    /// Use the authenticated principal ID and an operator-supplied reason
    /// suitable for audit. The actor must come from the trusted caller.
    pub fn new(actor: &str, reason: &str) -> Result<Self, JobError> {
        if actor.trim().is_empty()
            || actor.len() > 128
            || actor.chars().any(char::is_control)
            || reason.trim().is_empty()
            || reason.len() > 512
            || reason.chars().any(char::is_control)
        {
            return Err(JobError::InvalidRedrive);
        }
        Ok(Self {
            actor: actor.into(),
            reason: reason.into(),
        })
    }

    pub fn actor(&self) -> &str {
        &self.actor
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

pub trait RedrivePolicy {
    fn permits(&self, job: &FailedJob, request: &RedriveRequest) -> bool;
}

/// An authorization tied to a particular failed attempt. Only a successful
/// policy check creates this value. The store must compare the snapshot before
/// committing the transition and audit.
pub struct AuthorizedRedrive {
    job: FailedJob,
    request: RedriveRequest,
}

impl AuthorizedRedrive {
    pub fn authorize(
        job: FailedJob,
        request: RedriveRequest,
        policy: &impl RedrivePolicy,
    ) -> Result<Self, JobError> {
        if !policy.permits(&job, &request) {
            return Err(JobError::RedriveDenied);
        }
        Ok(Self { job, request })
    }

    pub fn job(&self) -> &FailedJob {
        &self.job
    }

    pub fn request(&self) -> &RedriveRequest {
        &self.request
    }
}

#[derive(Clone)]
pub struct RedriveAudit {
    pub job: FailedJob,
    pub request: RedriveRequest,
    pub requeued_at: SystemTime,
    pub attempt_limit: u32,
}
