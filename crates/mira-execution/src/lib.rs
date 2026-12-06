//! Versioned jobs, transactional store rules and a bounded Tokio worker.
//!
//! A recovered job can run again. Use the stable effect key and a transactional
//! outbox with an idempotent destination when handling durable side effects.

#![forbid(unsafe_code)]

mod definition;
mod state;
mod store;
mod worker;
pub mod workflow;

pub use definition::*;
#[cfg(feature = "surrealdb")]
pub use state::surreal;
pub use state::*;
pub use store::*;
pub use worker::*;

use std::fmt;

/// Errors carry no job payload, handler panic text, or storage diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobError {
    InvalidName,
    InvalidVersion,
    InvalidPolicy,
    InvalidKey,
    InvalidRedrive,
    PayloadTooLarge,
    DuplicateJob,
    UnknownJob,
    NotFound,
    InvalidState,
    StaleAttempt,
    CancelRequested,
    IdempotencyConflict,
    RedriveDenied,
    LimitExceeded,
    StoreUnavailable,
    StoreTimeout,
    WorkerBusy,
    WorkerTask,
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidName => "invalid job name",
            Self::InvalidVersion => "invalid job version",
            Self::InvalidPolicy => "invalid job or worker policy",
            Self::InvalidKey => "invalid idempotency key",
            Self::InvalidRedrive => "invalid redrive metadata",
            Self::PayloadTooLarge => "job or effect payload exceeds its size limit",
            Self::DuplicateJob => "job version is already registered",
            Self::UnknownJob => "job version is unregistered",
            Self::NotFound => "job does not exist",
            Self::InvalidState => "job transition is invalid in its current state",
            Self::StaleAttempt => "job attempt fence rejected",
            Self::CancelRequested => "job cancellation was requested",
            Self::IdempotencyConflict => "idempotency key already represents different bytes",
            Self::RedriveDenied => "job redrive authorization denied or stale",
            Self::LimitExceeded => "job counter or time limit exceeded",
            Self::StoreUnavailable => "job store unavailable",
            Self::StoreTimeout => "job store operation timed out",
            Self::WorkerBusy => "job worker has no available slot",
            Self::WorkerTask => "job worker task did not finish normally",
        })
    }
}

impl std::error::Error for JobError {}
