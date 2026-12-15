mod support;

use mira_execution::*;
use std::future::pending;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;
use support::*;
use tokio::sync::Notify;
use tokio::time;

#[test]
fn registry_validates_versions_and_input_bounds() {
    for invalid in ["", "2abc", "Upper", "bad/name", "naïve", "test\n"] {
        assert_eq!(JobName::new(invalid), Err(JobError::InvalidName));
    }
    assert!(JobName::new(&"a".repeat(64)).is_ok());
    assert_eq!(JobName::new(&"a".repeat(65)), Err(JobError::InvalidName));
    assert_eq!(
        JobKey::new(JobName::new("example").unwrap(), 0),
        Err(JobError::InvalidVersion)
    );
    assert_eq!(
        RetryPolicy::new(0, seconds(1), seconds(2), Duration::ZERO, 0),
        Err(JobError::InvalidPolicy)
    );
    assert_eq!(
        LeasePolicy::new(seconds(2), seconds(2), seconds(9)),
        Err(JobError::InvalidPolicy)
    );
    let mut registry = JobRegistry::default();
    registry.register(definition(1, 2), TestJob).unwrap();
    assert_eq!(
        registry.register(definition(1, 2), TestJob),
        Err(JobError::DuplicateJob)
    );
    assert!(matches!(
        NewJob::new(&registry, &key(2), vec![], None),
        Err(JobError::UnknownJob)
    ));
    assert!(matches!(
        NewJob::new(&registry, &key(1), vec![0; 9], None),
        Err(JobError::PayloadTooLarge)
    ));
    registry.register(definition(2, 2), TestJob).unwrap();
    assert!(NewJob::new(&registry, &key(2), vec![0; 8], None).is_ok());
    assert!(matches!(EnqueueKey::new("   "), Err(JobError::InvalidKey)));
    assert!(matches!(
        OutboxEffect::new(
            EffectIdempotencyKey::new("effect").unwrap(),
            vec![0; MAX_PAYLOAD_BYTES + 1]
        ),
        Err(JobError::PayloadTooLarge)
    ));
    assert_eq!(
        registry.definition(&key(1)).unwrap().retry().max_attempts(),
        2
    );
}

#[test]
fn backoff_is_deterministic_and_bounded() {
    let policy = RetryPolicy::new(8, seconds(2), seconds(9), seconds(1), 123).unwrap();
    let samples: Vec<_> = (1..=100).map(|id| policy.backoff(id, 1, 1)).collect();
    assert!(
        samples
            .iter()
            .all(|sample| (seconds(2)..=seconds(3)).contains(sample))
    );
    assert!(samples.windows(2).any(|pair| pair[0] != pair[1]));
    assert_eq!(samples[0], policy.backoff(1, 1, 1));
    assert_eq!(policy.backoff(1, u32::MAX, u32::MAX), seconds(9));
}

#[tokio::test]
async fn only_one_racing_claim_wins() {
    let store = Arc::new(MemoryStore::default());
    let registry = registry(TestJob, 3);
    let id = enqueue(&store, &registry, &[0]).await;
    let ready = Arc::new(Barrier::new(8));
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let store = store.clone();
            let ready = ready.clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap();
                ready.wait();
                rt.block_on(store.claim_next(&[key(1)]))
                    .unwrap()
                    .map(|claim| claim.fence)
            })
        })
        .collect();
    let wins: Vec<_> = threads
        .into_iter()
        .filter_map(|thread| thread.join().unwrap())
        .collect();
    assert_eq!(
        wins,
        [AttemptFence {
            job_id: id,
            attempt: 1
        }]
    );
    assert_eq!(store.read(id, JobRecord::state), JobState::Running);
}

#[tokio::test(start_paused = true)]
async fn reclaim_and_stale_operations_preserve_the_new_attempt() {
    let store = MemoryStore::default();
    let registry = registry(TestJob, 3);
    let id = enqueue(&store, &registry, &[0]).await;
    let a = claim(&store).await.fence;
    assert_eq!(a.attempt, 1);
    time::advance(seconds(10)).await;
    assert_eq!(store.complete(a).await, Err(JobError::StaleAttempt));
    assert_eq!(store.reclaim_expired(0).await, Ok(0));
    assert_eq!(store.reclaim_expired(1).await, Ok(1));
    assert_eq!(store.read(id, JobRecord::state), JobState::RetryScheduled);
    assert!(store.claim_next(&[key(1)]).await.unwrap().is_none());
    time::advance(seconds(2)).await;
    let b = claim(&store).await.fence;
    assert_eq!(b.attempt, 2);
    assert_eq!(store.heartbeat(a).await, Err(JobError::StaleAttempt));
    assert_eq!(store.complete(a).await, Err(JobError::StaleAttempt));
    assert_eq!(store.schedule_retry(a).await, Err(JobError::StaleAttempt));
    assert_eq!(
        store.fail(a, Failure::Handler).await,
        Err(JobError::StaleAttempt)
    );
    assert_eq!(store.cancel(a).await, Err(JobError::StaleAttempt));
    assert_eq!(
        store.stage_effect(a, effect(b"late")).await,
        Err(JobError::StaleAttempt)
    );
    assert_eq!(store.read(id, JobRecord::state), JobState::Running);
    assert_eq!(store.complete(b).await, Ok(()));
    assert_eq!(store.complete(a).await, Err(JobError::StaleAttempt));
    assert_eq!(store.complete(b).await, Err(JobError::StaleAttempt));
    assert_eq!(store.request_cancel(id).await, Err(JobError::InvalidState));
    assert_eq!(store.read(id, JobRecord::state), JobState::Succeeded);
}

struct OperatorPolicy;

impl RedrivePolicy for OperatorPolicy {
    fn permits(&self, job: &FailedJob, request: &RedriveRequest) -> bool {
        job.key == key(1) && request.actor() == "operator"
    }
}

#[tokio::test(start_paused = true)]
async fn retry_exhaustion_and_redrive_preserve_lifetime_attempts() {
    let store = Arc::new(MemoryStore::default());
    let registry = registry(TestJob, 2);
    let worker = JobWorker::new(store.clone(), registry.clone(), 1, seconds(1)).unwrap();
    let id = enqueue(&store, &registry, &[1]).await;
    assert_eq!(worker.run_one().await, Ok(Some(JobState::RetryScheduled)));
    assert_eq!(
        store.read(id, JobRecord::retry_at),
        Some(store.now() + seconds(2))
    );
    assert_eq!(worker.run_one().await, Ok(None));
    time::advance(seconds(2)).await;
    assert_eq!(worker.run_one().await, Ok(Some(JobState::Failed)));
    assert_eq!(
        store.read(id, JobRecord::failure),
        Some(Failure::RetryExhausted)
    );
    assert_eq!(worker.run_one().await, Ok(None));
    assert_eq!(store.request_cancel(id).await, Err(JobError::InvalidState));

    let failed = store.read(id, JobRecord::failed_job).unwrap();
    assert_eq!(failed.attempt, 2);
    let denied = RedriveRequest::new("viewer", "recovered dependency").unwrap();
    assert!(matches!(
        AuthorizedRedrive::authorize(failed.clone(), denied, &OperatorPolicy),
        Err(JobError::RedriveDenied)
    ));
    let request = RedriveRequest::new("operator", "recovered dependency").unwrap();
    let authorization =
        || AuthorizedRedrive::authorize(failed.clone(), request.clone(), &OperatorPolicy).unwrap();
    let audit = store.redrive(authorization()).await.unwrap();
    assert_eq!(audit.job, failed);
    assert_eq!(audit.request.actor(), "operator");
    assert_eq!(audit.request.reason(), "recovered dependency");
    assert_eq!(audit.requeued_at, store.now());
    assert_eq!(audit.attempt_limit, 4);
    assert_eq!(store.counts(), (0, 1));
    assert_eq!(store.read(id, JobRecord::state), JobState::Queued);
    let new = claim(&store).await.fence;
    assert_eq!(new.attempt, 3);
    assert_eq!(
        store.schedule_retry(new).await,
        Ok(JobState::RetryScheduled)
    );
    assert_eq!(
        store.read(id, JobRecord::retry_at),
        Some(store.now() + seconds(2))
    );
    time::advance(seconds(2)).await;
    assert_eq!(worker.run_one().await, Ok(Some(JobState::Failed)));
    assert!(matches!(
        store.redrive(authorization()).await,
        Err(JobError::RedriveDenied)
    ));
    assert_eq!(store.read(id, JobRecord::failed_job).unwrap().attempt, 4);
    assert_eq!(store.counts(), (0, 1));
}

#[tokio::test(start_paused = true)]
async fn cancellation_states_and_expiry_are_fenced() {
    let store = MemoryStore::default();
    let registry = registry(TestJob, 2);
    let queued = enqueue(&store, &registry, &[0]).await;
    assert_eq!(store.request_cancel(queued).await, Ok(JobState::Cancelled));
    let retry = enqueue(&store, &registry, &[0]).await;
    assert_eq!(
        store.schedule_retry(claim(&store).await.fence).await,
        Ok(JobState::RetryScheduled)
    );
    assert_eq!(store.request_cancel(retry).await, Ok(JobState::Cancelled));
    let running = enqueue(&store, &registry, &[0]).await;
    let fence = claim(&store).await.fence;
    assert_eq!(store.cancel(fence).await, Err(JobError::InvalidState));
    assert_eq!(
        store.stage_effect(fence, effect(b"dispatched")).await,
        Ok(Deduplication::Inserted(()))
    );
    assert_eq!(
        store.request_cancel(running).await,
        Ok(JobState::CancelRequested)
    );
    assert_eq!(store.complete(fence).await, Err(JobError::CancelRequested));
    assert_eq!(
        store.schedule_retry(fence).await,
        Err(JobError::CancelRequested)
    );
    assert_eq!(
        store.fail(fence, Failure::Handler).await,
        Err(JobError::CancelRequested)
    );
    assert_eq!(
        store.stage_effect(fence, effect(b"dispatched")).await,
        Err(JobError::CancelRequested)
    );
    time::advance(seconds(5)).await;
    assert_eq!(
        store.heartbeat(fence).await,
        Ok(Heartbeat::CancelRequested {
            valid_for: seconds(5)
        })
    );
    time::advance(seconds(5)).await;
    assert_eq!(store.cancel(fence).await, Err(JobError::StaleAttempt));
    assert_eq!(store.reclaim_expired(1).await, Ok(1));
    assert_eq!(store.complete(fence).await, Err(JobError::StaleAttempt));
    assert_eq!(
        store.request_cancel(running).await,
        Err(JobError::InvalidState)
    );
    assert_eq!(store.read(running, JobRecord::state), JobState::Cancelled);
    assert_eq!(store.counts(), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn idempotency_is_stable_through_retries_and_terminal_state() {
    let store = MemoryStore::default();
    let registry = registry(TestJob, 2);
    let request = |payload: u8| {
        NewJob::new(
            &registry,
            &key(1),
            vec![payload],
            Some(EnqueueKey::new("one").unwrap()),
        )
        .unwrap()
    };
    let Deduplication::Inserted(id) = store.enqueue(request(0)).await.unwrap() else {
        panic!("first enqueue must insert")
    };
    assert_eq!(
        store.enqueue(request(0)).await,
        Ok(Deduplication::Existing(id))
    );
    assert_eq!(
        store.enqueue(request(1)).await,
        Err(JobError::IdempotencyConflict)
    );
    let a = claim(&store).await.fence;
    assert_eq!(
        store.stage_effect(a, effect(b"same")).await,
        Ok(Deduplication::Inserted(()))
    );
    assert_eq!(store.schedule_retry(a).await, Ok(JobState::RetryScheduled));
    time::advance(seconds(2)).await;
    let b = claim(&store).await.fence;
    assert_eq!(
        store.stage_effect(b, effect(b"same")).await,
        Ok(Deduplication::Existing(()))
    );
    assert_eq!(
        store.stage_effect(b, effect(b"new")).await,
        Err(JobError::IdempotencyConflict)
    );
    store.fail(b, Failure::Handler).await.unwrap();
    let snapshot = store.read(id, JobRecord::failed_job).unwrap();
    let redrive = AuthorizedRedrive::authorize(
        snapshot,
        RedriveRequest::new("operator", "resume").unwrap(),
        &OperatorPolicy,
    )
    .unwrap();
    store.redrive(redrive).await.unwrap();
    let c = claim(&store).await.fence;
    assert_eq!(
        store.stage_effect(c, effect(b"same")).await,
        Ok(Deduplication::Existing(()))
    );
    store.complete(c).await.unwrap();
    assert_eq!(
        store.enqueue(request(0)).await,
        Ok(Deduplication::Existing(id))
    );
    assert_eq!(store.counts(), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn renewals_cannot_cross_the_hard_execution_deadline() {
    let store = MemoryStore::default();
    let registry = registry(TestJob, 1);
    let id = enqueue(&store, &registry, &[0]).await;
    let claim = claim(&store).await;
    assert_eq!(claim.deadline_at, store.now() + seconds(15));
    time::advance(seconds(8)).await;
    assert_eq!(
        store.heartbeat(claim.fence).await,
        Ok(Heartbeat::Renewed {
            valid_for: seconds(7)
        })
    );
    time::advance(seconds(7)).await;
    assert_eq!(
        store.heartbeat(claim.fence).await,
        Err(JobError::StaleAttempt)
    );
    assert_eq!(store.reclaim_expired(1).await, Ok(1));
    assert_eq!(
        store.read(id, JobRecord::failure),
        Some(Failure::LeaseExpired)
    );
}

struct ControlledJob {
    store: Arc<MemoryStore>,
    started: Arc<Notify>,
    attempts: Arc<AtomicUsize>,
}

impl Job for ControlledJob {
    type Input = u8;

    fn decode(&self, payload: &[u8]) -> Result<Self::Input, InvalidPayload> {
        TestJob.decode(payload)
    }

    async fn run(&self, mut context: JobContext, input: u8) -> Result<(), HandlerError> {
        self.attempts
            .store(context.fence().attempt as usize, Ordering::SeqCst);
        match input {
            0 => {
                assert_eq!(
                    self.store
                        .stage_effect(context.fence(), effect(b"before cancellation"))
                        .await,
                    Ok(Deduplication::Inserted(()))
                );
                self.started.notify_one();
                context.cancelled().await;
                assert!(context.is_cancel_requested());
                assert_eq!(
                    self.store
                        .stage_effect(context.fence(), effect(b"after cancellation"))
                        .await,
                    Err(JobError::CancelRequested)
                );
            }
            1 if context.fence().attempt == 1 => {
                self.started.notify_one();
                pending::<()>().await;
            }
            2 => {
                assert_eq!(
                    self.store.request_cancel(context.fence().job_id).await,
                    Ok(JobState::CancelRequested)
                );
            }
            _ => {}
        }
        Ok(())
    }
}

fn controlled(
    store: &Arc<MemoryStore>,
    max_attempts: u32,
) -> (Arc<JobRegistry>, Arc<Notify>, Arc<AtomicUsize>) {
    let started = Arc::new(Notify::new());
    let attempts = Arc::new(AtomicUsize::new(0));
    let job = ControlledJob {
        store: store.clone(),
        started: started.clone(),
        attempts: attempts.clone(),
    };
    (registry(job, max_attempts), started, attempts)
}

#[tokio::test(start_paused = true)]
async fn worker_heartbeats_and_cooperatively_cancels_an_active_handler() {
    let store = Arc::new(MemoryStore::default());
    let (registry, started, _) = controlled(&store, 2);
    let id = enqueue(&store, &registry, &[0]).await;
    let worker = JobWorker::new(store.clone(), registry, 1, seconds(1)).unwrap();
    let worker = tokio::spawn(async move { worker.run_one().await });
    started.notified().await;
    // Run past the initial lease, allowing each heartbeat to renew it.
    for _ in 0..6 {
        time::sleep(seconds(2)).await;
        tokio::task::yield_now().await;
    }
    assert!(!worker.is_finished());
    assert_eq!(store.read(id, JobRecord::state), JobState::Running);
    assert_eq!(
        store.request_cancel(id).await,
        Ok(JobState::CancelRequested)
    );
    assert_eq!(worker.await.unwrap(), Ok(Some(JobState::Cancelled)));
    assert_eq!(store.read(id, JobRecord::state), JobState::Cancelled);
    assert_eq!(store.counts(), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn cancellation_and_success_respect_the_order_of_store_commits() {
    let store = Arc::new(MemoryStore::default());
    let (registry, _, _) = controlled(&store, 2);
    let cancelled = enqueue(&store, &registry, &[2]).await;
    let succeeded = enqueue(&store, &registry, &[3]).await;
    let worker = JobWorker::new(store.clone(), registry, 1, seconds(1)).unwrap();
    assert_eq!(worker.run_one().await, Ok(Some(JobState::Cancelled)));
    assert_eq!(store.read(cancelled, JobRecord::state), JobState::Cancelled);
    assert_eq!(worker.run_one().await, Ok(Some(JobState::Succeeded)));
    assert_eq!(
        store.request_cancel(succeeded).await,
        Err(JobError::InvalidState)
    );
    assert_eq!(store.read(succeeded, JobRecord::state), JobState::Succeeded);
}

#[tokio::test(start_paused = true)]
async fn dropping_worker_recovers_the_job_for_another_worker() {
    let store = Arc::new(MemoryStore::default());
    let (registry, started, attempts) = controlled(&store, 2);
    let id = enqueue(&store, &registry, &[1]).await;
    let worker = JobWorker::new(store.clone(), registry.clone(), 1, seconds(1)).unwrap();
    let running = tokio::spawn(async move { worker.run_one().await });
    started.notified().await;
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    running.abort();
    assert!(running.await.unwrap_err().is_cancelled());
    assert_eq!(store.read(id, JobRecord::state), JobState::Running);
    time::advance(seconds(10)).await;
    let replacement = JobWorker::new(store.clone(), registry, 1, seconds(1)).unwrap();
    assert_eq!(replacement.run_one().await, Ok(None));
    assert_eq!(store.read(id, JobRecord::state), JobState::RetryScheduled);
    time::advance(seconds(2)).await;
    assert_eq!(replacement.run_one().await, Ok(Some(JobState::Succeeded)));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn settlement_releases_the_slot_at_the_earlier_deadline() {
    for (input, fault, timeout, expected, state) in [
        (
            3,
            Fault::CompleteHang,
            30,
            JobError::StaleAttempt,
            JobState::Running,
        ),
        (
            2,
            Fault::CancelHang,
            30,
            JobError::StaleAttempt,
            JobState::CancelRequested,
        ),
        (
            3,
            Fault::CompleteHang,
            1,
            JobError::StoreTimeout,
            JobState::Running,
        ),
    ] {
        let store = Arc::new(MemoryStore::default());
        let (registry, _, _) = controlled(&store, 2);
        let id = enqueue(&store, &registry, &[input]).await;
        let worker = JobWorker::new(store.clone(), registry, 1, seconds(timeout)).unwrap();
        store.fault(fault);
        let start = time::Instant::now();
        assert_eq!(worker.run_one().await, Err(expected));
        assert_eq!(start.elapsed(), seconds(timeout.min(10)));
        assert_eq!(store.read(id, JobRecord::state), state);
        assert_eq!(worker.run_one().await, Ok(None));
        if timeout > 10 {
            let recovered = if input == 2 {
                JobState::Cancelled
            } else {
                JobState::RetryScheduled
            };
            assert_eq!(store.read(id, JobRecord::state), recovered);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn delayed_settlement_poll_preserves_the_first_deadline() {
    for timeout in [10, 30] {
        let store = Arc::new(MemoryStore::default());
        let (registry, _, _) = controlled(&store, 2);
        enqueue(&store, &registry, &[3]).await;
        let worker = JobWorker::new(store.clone(), registry, 1, seconds(timeout)).unwrap();
        store.fault(Fault::CompleteHang);
        let mut attempt = std::pin::pin!(worker.run_one());
        assert!(time::timeout(seconds(1), &mut attempt).await.is_err());
        // Resume polling after both the ten-second lease and store timeout.
        time::advance(seconds(31)).await;
        assert_eq!(attempt.await, Err(JobError::StaleAttempt));
    }
}

#[tokio::test(start_paused = true)]
async fn timeout_and_ambiguous_completion_preserve_store_truth() {
    let store = Arc::new(MemoryStore::default());
    let (registry, started, _) = controlled(&store, 2);
    let timed_out = enqueue(&store, &registry, &[1]).await;
    let worker = Arc::new(JobWorker::new(store.clone(), registry.clone(), 1, seconds(1)).unwrap());
    let active = worker.clone();
    let running = tokio::spawn(async move { active.run_one().await });
    started.notified().await;
    store.fault(Fault::HeartbeatHang);
    assert_eq!(running.await.unwrap(), Err(JobError::StoreTimeout));
    assert_eq!(store.read(timed_out, JobRecord::state), JobState::Running);

    let unavailable = enqueue(&store, &registry, &[3]).await;
    store.fault(Fault::CompleteUnavailable);
    assert_eq!(worker.run_one().await, Err(JobError::StoreUnavailable));
    assert_eq!(store.read(unavailable, JobRecord::state), JobState::Running);

    let committed = enqueue(&store, &registry, &[3]).await;
    store.fault(Fault::CompleteAfterCommit);
    assert_eq!(worker.run_one().await, Err(JobError::StoreUnavailable));
    assert_eq!(store.read(committed, JobRecord::state), JobState::Succeeded);
    assert_eq!(worker.run_one().await, Ok(None));
}

#[tokio::test(start_paused = true)]
async fn handler_errors_and_panics_have_explicit_failure_outcomes() {
    let store = Arc::new(MemoryStore::default());
    let registry = registry(TestJob, 2);
    let worker = JobWorker::new(store.clone(), registry.clone(), 1, seconds(1)).unwrap();
    for (payload, failure) in [
        (&[][..], Failure::InvalidPayload),
        (&[2], Failure::Handler),
        (&[3], Failure::HandlerPanicked),
    ] {
        let id = enqueue(&store, &registry, payload).await;
        assert_eq!(worker.run_one().await, Ok(Some(JobState::Failed)));
        assert_eq!(store.read(id, JobRecord::failure), Some(failure));
    }
    enqueue(&store, &registry, &[0]).await;
    assert_eq!(worker.run_one().await, Ok(Some(JobState::Succeeded)));
}

#[tokio::test]
async fn deployment_without_a_job_version_leaves_it_unclaimed() {
    let store = Arc::new(MemoryStore::default());
    let registry = registry(TestJob, 2);
    let id = enqueue(&store, &registry, &[0]).await;
    let worker = JobWorker::new(
        store.clone(),
        Arc::new(JobRegistry::default()),
        1,
        seconds(1),
    )
    .unwrap();
    assert_eq!(worker.run_one().await, Ok(None));
    assert_eq!(store.read(id, JobRecord::state), JobState::Queued);
}

struct GatedJob {
    started: Arc<tokio::sync::Semaphore>,
    release: Arc<tokio::sync::Semaphore>,
}

impl Job for GatedJob {
    type Input = ();

    fn decode(&self, _: &[u8]) -> Result<(), InvalidPayload> {
        Ok(())
    }

    async fn run(&self, _: JobContext, (): ()) -> Result<(), HandlerError> {
        self.started.add_permits(1);
        self.release.acquire().await.unwrap().forget();
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn batch_and_single_poll_share_the_worker_concurrency_limit() {
    let store = Arc::new(MemoryStore::default());
    let started = Arc::new(tokio::sync::Semaphore::new(0));
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let registry = registry(
        GatedJob {
            started: started.clone(),
            release: release.clone(),
        },
        2,
    );
    enqueue(&store, &registry, &[]).await;
    enqueue(&store, &registry, &[]).await;
    let waiting = enqueue(&store, &registry, &[]).await;
    let worker = Arc::new(JobWorker::new(store.clone(), registry, 2, seconds(1)).unwrap());
    let polling = worker.clone();
    let batch = tokio::spawn(async move { polling.run_batch().await });
    started.acquire_many(2).await.unwrap().forget();
    assert_eq!(worker.run_one().await, Err(JobError::WorkerBusy));
    assert_eq!(store.read(waiting, JobRecord::state), JobState::Queued);
    release.add_permits(2);
    assert_eq!(
        batch.await.unwrap().unwrap(),
        vec![Ok(JobState::Succeeded), Ok(JobState::Succeeded)]
    );
    release.add_permits(1);
    assert_eq!(worker.run_one().await, Ok(Some(JobState::Succeeded)));
}

#[tokio::test(start_paused = true)]
async fn worker_stops_a_pending_handler_at_its_execution_deadline() {
    struct PendingJob {
        started: Arc<Notify>,
        stopped: Arc<Notify>,
    }

    struct NotifyOnDrop(Arc<Notify>);

    impl Drop for NotifyOnDrop {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }

    impl Job for PendingJob {
        type Input = ();

        fn decode(&self, _: &[u8]) -> Result<(), InvalidPayload> {
            Ok(())
        }

        async fn run(&self, _: JobContext, (): ()) -> Result<(), HandlerError> {
            let _stop = NotifyOnDrop(self.stopped.clone());
            self.started.notify_one();
            pending().await
        }
    }

    let store = Arc::new(MemoryStore::default());
    let started = Arc::new(Notify::new());
    let stopped = Arc::new(Notify::new());
    let registry = registry(
        PendingJob {
            started: started.clone(),
            stopped: stopped.clone(),
        },
        1,
    );
    let id = enqueue(&store, &registry, &[]).await;
    let worker = JobWorker::new(store.clone(), registry, 1, seconds(1)).unwrap();
    let running = tokio::spawn(async move { worker.run_one().await });
    started.notified().await;
    assert_eq!(running.await.unwrap(), Err(JobError::StaleAttempt));
    assert_eq!(store.now(), std::time::SystemTime::UNIX_EPOCH + seconds(15));
    stopped.notified().await;
    assert_eq!(store.reclaim_expired(1).await, Ok(1));
    assert_eq!(
        store.read(id, JobRecord::failure),
        Some(Failure::LeaseExpired)
    );
}
