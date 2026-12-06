//! Bounded, versioned sequences of durable jobs and event waits.

use crate::{
    EnqueueKey, JobError, JobId, JobKey, JobName, JobRegistry, JobState, MAX_PAYLOAD_BYTES, NewJob,
};

pub const MAX_WORKFLOW_STEPS: usize = 32;

#[derive(Clone, PartialEq, Eq)]
pub struct WorkflowId(EnqueueKey);

impl WorkflowId {
    /// A caller-assigned run identifier, unique in the store for the run's life.
    pub fn new(id: &str) -> Result<Self, JobError> {
        EnqueueKey::new(id).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

pub enum WorkflowStep {
    Job(NewJob),
    Wait(JobName),
}

impl WorkflowStep {
    /// The job policy and bounded input are captured in the workflow plan.
    pub fn job(registry: &JobRegistry, key: &JobKey, payload: Vec<u8>) -> Result<Self, JobError> {
        Ok(Self::Job(NewJob::new(registry, key, payload, None)?))
    }

    pub fn wait(event: JobName) -> Self {
        Self::Wait(event)
    }
}

pub struct WorkflowDefinition {
    key: JobKey,
    steps: Vec<WorkflowStep>,
}

impl WorkflowDefinition {
    pub fn new(key: JobKey, steps: Vec<WorkflowStep>) -> Result<Self, JobError> {
        if steps.is_empty() || steps.len() > MAX_WORKFLOW_STEPS {
            return Err(JobError::InvalidPolicy);
        }
        // A run and its cursor own job creation. Caller enqueue keys would
        // imply a separate deduplication scope.
        if steps
            .iter()
            .any(|step| matches!(step, WorkflowStep::Job(job) if job.idempotency_key().is_some()))
        {
            return Err(JobError::InvalidKey);
        }
        let bytes: usize = steps
            .iter()
            .map(|step| match step {
                WorkflowStep::Job(job) => job.payload().len(),
                WorkflowStep::Wait(_) => 0,
            })
            .sum();
        if bytes > MAX_PAYLOAD_BYTES {
            return Err(JobError::PayloadTooLarge);
        }
        Ok(Self { key, steps })
    }

    pub fn key(&self) -> &JobKey {
        &self.key
    }

    pub fn steps(&self) -> &[WorkflowStep] {
        &self.steps
    }
}

pub struct WorkflowSignal {
    id: EnqueueKey,
    step: u32,
    name: JobName,
    payload: Vec<u8>,
}

impl WorkflowSignal {
    /// An event ID may be reused only for exact redelivery to the same run.
    pub fn new(id: &str, step: u32, name: JobName, payload: Vec<u8>) -> Result<Self, JobError> {
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(JobError::PayloadTooLarge);
        }
        Ok(Self {
            id: EnqueueKey::new(id)?,
            step,
            name,
            payload,
        })
    }
    pub fn id(&self) -> &str {
        self.id.as_str()
    }

    pub fn step(&self) -> u32 {
        self.step
    }

    pub fn name(&self) -> &JobName {
        &self.name
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowState {
    Ready,
    RunningJob(JobId),
    WaitingEvent(JobName),
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowStatus {
    pub definition: JobKey,
    /// Zero-based position. On success it equals the number of steps.
    pub cursor: u32,
    pub state: WorkflowState,
}

pub enum WorkflowCheckpoint {
    Job {
        job: JobId,
        outcome: JobState,
    },
    Event {
        id: String,
        name: JobName,
        payload: Vec<u8>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflows_bound_steps_and_event_payloads() {
        let name = JobName::new("fixture").unwrap();
        let key = JobKey::new(name.clone(), 1).unwrap();
        assert!(matches!(
            WorkflowDefinition::new(key.clone(), vec![]),
            Err(JobError::InvalidPolicy)
        ));
        let steps = (0..=MAX_WORKFLOW_STEPS)
            .map(|_| WorkflowStep::wait(name.clone()))
            .collect();
        assert!(matches!(
            WorkflowDefinition::new(key, steps),
            Err(JobError::InvalidPolicy)
        ));
        assert!(matches!(
            WorkflowSignal::new("e", 0, name, vec![0; MAX_PAYLOAD_BYTES + 1]),
            Err(JobError::PayloadTooLarge)
        ));
        assert!(matches!(WorkflowId::new(" "), Err(JobError::InvalidKey)));
    }
}
