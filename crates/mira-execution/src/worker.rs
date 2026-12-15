use crate::definition::{DispatchOutcome, MAX_POLICY_DURATION};
use crate::{
    AttemptFence, ClaimedJob, Failure, Heartbeat, JobError, JobKey, JobRegistry, JobState, JobStore,
};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{self, Instant, MissedTickBehavior};

/// Handler access to its attempt and cooperative cancellation signal.
/// The fence also identifies the job for the store's outbox operation.
pub struct JobContext {
    fence: AttemptFence,
    cancellation: watch::Receiver<bool>,
}

impl JobContext {
    pub fn fence(&self) -> AttemptFence {
        self.fence
    }

    pub fn is_cancel_requested(&self) -> bool {
        *self.cancellation.borrow()
    }

    /// Also wakes when the attempt supervisor is dropped.
    pub async fn cancelled(&mut self) {
        let _ = self.cancellation.wait_for(|requested| *requested).await;
    }
}

/// Polling worker with a shared in-flight limit per instance. Construct in
/// an application-owned Tokio runtime and poll with a bounded idle delay.
pub struct JobWorker<S> {
    store: Arc<S>,
    registry: Arc<JobRegistry>,
    supported: Vec<JobKey>,
    slots: Arc<Semaphore>,
    concurrency: usize,
    store_timeout: Duration,
}

impl<S: JobStore> JobWorker<S> {
    pub fn new(
        store: Arc<S>,
        registry: Arc<JobRegistry>,
        concurrency: usize,
        store_timeout: Duration,
    ) -> Result<Self, JobError> {
        if !(1..=1024).contains(&concurrency)
            || store_timeout.is_zero()
            || store_timeout > MAX_POLICY_DURATION
        {
            return Err(JobError::InvalidPolicy);
        }
        let supported = registry.keys().cloned().collect();
        Ok(Self {
            store,
            registry,
            supported,
            slots: Arc::new(Semaphore::new(concurrency)),
            concurrency,
            store_timeout,
        })
    }

    /// Reclaims up to one expired attempt and dispatches at most one claim.
    pub async fn run_one(&self) -> Result<Option<JobState>, JobError> {
        let slot = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| JobError::WorkerBusy)?;
        self.store_call(self.store.reclaim_expired(1)).await?;
        self.run_slot(slot).await
    }

    /// Performs one bounded polling round. Returns each dispatched outcome or
    /// slot error. A reclaim failure stops the round before dispatch.
    pub async fn run_batch(self: &Arc<Self>) -> Result<Vec<Result<JobState, JobError>>, JobError> {
        self.store_call(self.store.reclaim_expired(self.concurrency))
            .await?;
        let mut tasks = JoinSet::new();
        for _ in 0..self.concurrency {
            let Ok(slot) = self.slots.clone().try_acquire_owned() else {
                break;
            };
            let worker = self.clone();
            tasks.spawn(async move { worker.run_slot(slot).await });
        }
        let mut outcomes = Vec::new();
        while let Some(result) = tasks.join_next().await {
            match result {
                Ok(Ok(Some(state))) => outcomes.push(Ok(state)),
                Ok(Ok(None)) => {}
                Ok(Err(error)) => outcomes.push(Err(error)),
                Err(_) => outcomes.push(Err(JobError::WorkerTask)),
            }
        }
        Ok(outcomes)
    }

    async fn run_slot(&self, slot: OwnedSemaphorePermit) -> Result<Option<JobState>, JobError> {
        let Some(claim) = self
            .store_call(self.store.claim_next(&self.supported))
            .await?
        else {
            return Ok(None);
        };
        self.execute(claim, Arc::new(slot)).await.map(Some)
    }

    async fn execute(
        &self,
        claim: ClaimedJob,
        slot: Arc<OwnedSemaphorePermit>,
    ) -> Result<JobState, JobError> {
        let fence = claim.fence;
        let policy = claim.definition.lease();
        let checked_at = Instant::now();
        // Confirm the claim is still live before entering application code.
        let mut lease_until = match self.store_call(self.store.heartbeat(fence)).await? {
            Heartbeat::Renewed { valid_for } => checked_at + valid_for.min(policy.duration()),
            Heartbeat::CancelRequested { valid_for } => {
                let until = checked_at + valid_for.min(policy.duration());
                return self.finish_cancel(fence, until).await;
            }
        };
        if Instant::now() >= lease_until {
            return Err(JobError::StaleAttempt);
        }
        let (cancel, cancellation) = watch::channel(false);
        let mut handler = JoinSet::new();
        let registry = self.registry.clone();
        let handler_slot = slot.clone();
        handler.spawn(async move {
            let _slot = handler_slot;
            if Instant::now() >= lease_until {
                return Err(JobError::StaleAttempt);
            }
            let context = JobContext {
                fence,
                cancellation,
            };
            Ok(registry
                .dispatch(claim.definition.key(), context, &claim.payload)
                .await)
        });

        let interval = policy.heartbeat_interval();
        let mut heartbeat = time::interval_at(checked_at + interval, interval);
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut cancelling = false;
        let outcome = loop {
            tokio::select! {
                biased;
                _ = time::sleep_until(lease_until) => return Err(JobError::StaleAttempt),
                result = handler.join_next() => {
                    break match result {
                        Some(Ok(outcome)) => outcome?,
                        Some(Err(error)) if error.is_panic() => {
                            DispatchOutcome::Fail(Failure::HandlerPanicked)
                        }
                        _ => return Err(JobError::WorkerTask),
                    };
                }
                _ = heartbeat.tick(), if !cancelling => {
                    let checked_at = Instant::now();
                    let renewed = self.lease_call(lease_until, self.store.heartbeat(fence)).await?;
                    match renewed {
                        Heartbeat::Renewed { valid_for } => {
                            lease_until = checked_at + valid_for.min(policy.duration());
                        }
                        Heartbeat::CancelRequested { valid_for } => {
                            cancelling = true;
                            lease_until = lease_until.min(checked_at + valid_for.min(policy.duration()));
                            cancel.send_replace(true);
                        }
                    }
                }
            }
        };
        if cancelling {
            return self.finish_cancel(fence, lease_until).await;
        }
        let result = match outcome {
            DispatchOutcome::Success => self
                .lease_call(lease_until, self.store.complete(fence))
                .await
                .map(|()| JobState::Succeeded),
            DispatchOutcome::Retry => {
                self.lease_call(lease_until, self.store.schedule_retry(fence))
                    .await
            }
            DispatchOutcome::Fail(failure) => self
                .lease_call(lease_until, self.store.fail(fence, failure))
                .await
                .map(|()| JobState::Failed),
        };
        match result {
            Err(JobError::CancelRequested) => self.finish_cancel(fence, lease_until).await,
            result => result,
        }
    }

    async fn finish_cancel(
        &self,
        fence: AttemptFence,
        lease_until: Instant,
    ) -> Result<JobState, JobError> {
        self.lease_call(lease_until, self.store.cancel(fence))
            .await?;
        Ok(JobState::Cancelled)
    }

    // A delayed acknowledgement can outlive the attempt. Leave reconciliation
    // to the next poll instead of holding a slot beyond the confirmed lease.
    async fn lease_call<T>(
        &self,
        lease_until: Instant,
        call: impl Future<Output = Result<T, JobError>>,
    ) -> Result<T, JobError> {
        let now = Instant::now();
        if now >= lease_until {
            return Err(JobError::StaleAttempt);
        }
        let store_until = now + self.store_timeout;
        let error = if lease_until <= store_until {
            JobError::StaleAttempt
        } else {
            JobError::StoreTimeout
        };
        time::timeout_at(lease_until.min(store_until), call)
            .await
            .map_err(|_| error)?
    }

    async fn store_call<T>(
        &self,
        call: impl Future<Output = Result<T, JobError>>,
    ) -> Result<T, JobError> {
        time::timeout(self.store_timeout, call)
            .await
            .map_err(|_| JobError::StoreTimeout)?
    }
}
