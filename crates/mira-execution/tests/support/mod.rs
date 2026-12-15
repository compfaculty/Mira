use mira_execution::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};
use tokio::time::Instant;

pub struct MemoryStore {
    start: Instant,
    data: Mutex<Data>,
}

#[derive(Default)]
struct Data {
    next: u64,
    jobs: BTreeMap<JobId, JobRecord>,
    enqueue_keys: BTreeMap<(JobKey, EnqueueKey), JobId>,
    effects: BTreeMap<(JobId, EffectIdempotencyKey), Vec<u8>>,
    redrives: Vec<RedriveAudit>,
    fault: Option<Fault>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    CompleteHang,
    CancelHang,
    CompleteUnavailable,
    CompleteAfterCommit,
    HeartbeatHang,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            data: Mutex::default(),
        }
    }
}

impl MemoryStore {
    pub fn fault(&self, fault: Fault) {
        self.data.lock().unwrap().fault = Some(fault);
    }

    pub fn read<T>(&self, id: JobId, read: impl FnOnce(&JobRecord) -> T) -> T {
        read(&self.data.lock().unwrap().jobs[&id])
    }

    pub fn now(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH + self.start.elapsed()
    }

    pub fn counts(&self) -> (usize, usize) {
        let data = self.data.lock().unwrap();
        (data.effects.len(), data.redrives.len())
    }

    fn transaction(&self) -> (MutexGuard<'_, Data>, SystemTime) {
        let data = self.data.lock().unwrap();
        (data, self.now())
    }

    fn fenced<T>(
        &self,
        fence: AttemptFence,
        write: impl FnOnce(&mut JobRecord, SystemTime) -> Result<T, JobError>,
    ) -> Result<T, JobError> {
        let (mut data, now) = self.transaction();
        write(data.active_record(fence)?, now)
    }
}

impl Data {
    fn active_record(&mut self, fence: AttemptFence) -> Result<&mut JobRecord, JobError> {
        self.jobs
            .get_mut(&fence.job_id)
            .ok_or(JobError::StaleAttempt)
    }
}

impl JobStore for MemoryStore {
    async fn enqueue(&self, job: NewJob) -> Result<Deduplication<JobId>, JobError> {
        let mut data = self.data.lock().unwrap();
        let key = job
            .idempotency_key()
            .map(|key| (job.definition().key().clone(), key.clone()));
        if let Some(id) = key.as_ref().and_then(|key| data.enqueue_keys.get(key)) {
            return if data.jobs[id].payload() == job.payload().as_ref() {
                Ok(Deduplication::Existing(*id))
            } else {
                Err(JobError::IdempotencyConflict)
            };
        }
        data.next = data.next.checked_add(1).ok_or(JobError::LimitExceeded)?;
        let id = JobId(data.next);
        data.jobs.insert(id, JobRecord::new(id, job));
        if let Some(key) = key {
            data.enqueue_keys.insert(key, id);
        }
        Ok(Deduplication::Inserted(id))
    }

    async fn claim_next(&self, supported: &[JobKey]) -> Result<Option<ClaimedJob>, JobError> {
        let (mut data, now) = self.transaction();
        for record in data.jobs.values_mut() {
            if supported.contains(record.definition().key())
                && let Some(claim) = record.claim(now)?
            {
                return Ok(Some(claim));
            }
        }
        Ok(None)
    }

    async fn heartbeat(&self, fence: AttemptFence) -> Result<Heartbeat, JobError> {
        {
            let (mut data, now) = self.transaction();
            if data.fault != Some(Fault::HeartbeatHang) {
                return data.active_record(fence)?.heartbeat(fence, now);
            }
            data.fault = None;
        }
        std::future::pending().await
    }

    async fn reclaim_expired(&self, limit: usize) -> Result<usize, JobError> {
        let (mut data, now) = self.transaction();
        let mut reclaimed = 0;
        for record in data.jobs.values_mut() {
            if reclaimed == limit {
                break;
            }
            reclaimed += usize::from(record.reclaim_expired(now)?);
        }
        Ok(reclaimed)
    }

    async fn complete(&self, fence: AttemptFence) -> Result<(), JobError> {
        if self.data.lock().unwrap().fault == Some(Fault::CompleteHang) {
            return std::future::pending().await;
        }
        let (mut data, now) = self.transaction();
        if data.fault == Some(Fault::CompleteUnavailable) {
            data.fault = None;
            return Err(JobError::StoreUnavailable);
        }
        data.active_record(fence)?.complete(fence, now)?;
        if data.fault == Some(Fault::CompleteAfterCommit) {
            data.fault = None;
            return Err(JobError::StoreUnavailable);
        }
        Ok(())
    }

    async fn schedule_retry(&self, fence: AttemptFence) -> Result<JobState, JobError> {
        self.fenced(fence, |record, now| record.schedule_retry(fence, now))
    }

    async fn fail(&self, fence: AttemptFence, failure: Failure) -> Result<(), JobError> {
        self.fenced(fence, |record, now| record.fail(fence, now, failure))
    }

    async fn cancel(&self, fence: AttemptFence) -> Result<(), JobError> {
        if self.data.lock().unwrap().fault == Some(Fault::CancelHang) {
            return std::future::pending().await;
        }
        self.fenced(fence, |record, now| record.cancel(fence, now))
    }

    async fn request_cancel(&self, id: JobId) -> Result<JobState, JobError> {
        let mut data = self.data.lock().unwrap();
        data.jobs
            .get_mut(&id)
            .ok_or(JobError::NotFound)?
            .request_cancel()
    }

    async fn redrive(&self, redrive: AuthorizedRedrive) -> Result<RedriveAudit, JobError> {
        let (mut data, now) = self.transaction();
        let audit = data
            .jobs
            .get_mut(&redrive.job().id)
            .ok_or(JobError::RedriveDenied)?
            .redrive(&redrive, now)?;
        data.redrives.push(audit.clone());
        Ok(audit)
    }

    async fn stage_effect(
        &self,
        fence: AttemptFence,
        effect: OutboxEffect,
    ) -> Result<Deduplication<()>, JobError> {
        use std::collections::btree_map::Entry;
        let (mut data, now) = self.transaction();
        data.active_record(fence)?.check_running(fence, now)?;
        match data.effects.entry((fence.job_id, effect.key().clone())) {
            Entry::Vacant(entry) => {
                entry.insert(effect.payload().to_vec());
                Ok(Deduplication::Inserted(()))
            }
            Entry::Occupied(entry) if entry.get() == effect.payload() => {
                Ok(Deduplication::Existing(()))
            }
            Entry::Occupied(_) => Err(JobError::IdempotencyConflict),
        }
    }
}

pub fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

pub fn key(version: u32) -> JobKey {
    JobKey::new(JobName::new("fixture.test").unwrap(), version).unwrap()
}

pub fn definition(version: u32, max_attempts: u32) -> JobDefinition {
    JobDefinition::new(
        key(version),
        8,
        RetryPolicy::new(max_attempts, seconds(2), seconds(8), Duration::ZERO, 0).unwrap(),
        LeasePolicy::new(seconds(10), seconds(2), seconds(15)).unwrap(),
    )
    .unwrap()
}

pub fn registry(job: impl Job, max_attempts: u32) -> Arc<JobRegistry> {
    let mut registry = JobRegistry::default();
    registry.register(definition(1, max_attempts), job).unwrap();
    Arc::new(registry)
}

pub async fn enqueue(store: &MemoryStore, registry: &JobRegistry, payload: &[u8]) -> JobId {
    let request = NewJob::new(registry, &key(1), payload.to_vec(), None).unwrap();
    match store.enqueue(request).await.unwrap() {
        Deduplication::Inserted(id) => id,
        Deduplication::Existing(_) => panic!("unkeyed enqueue was deduplicated"),
    }
}

pub async fn claim(store: &MemoryStore) -> ClaimedJob {
    store.claim_next(&[key(1)]).await.unwrap().unwrap()
}

pub fn effect(bytes: &[u8]) -> OutboxEffect {
    OutboxEffect::new(
        EffectIdempotencyKey::new("fixture-effect").unwrap(),
        bytes.to_vec(),
    )
    .unwrap()
}

pub struct TestJob;

impl Job for TestJob {
    type Input = u8;

    fn decode(&self, payload: &[u8]) -> Result<Self::Input, InvalidPayload> {
        let [operation] = payload else {
            return Err(InvalidPayload);
        };
        Ok(*operation)
    }

    async fn run(&self, _: JobContext, input: u8) -> Result<(), HandlerError> {
        match input {
            0 => Ok(()),
            1 => Err(HandlerError::Retryable),
            2 => Err(HandlerError::Permanent),
            _ => panic!("synthetic handler panic"),
        }
    }
}
