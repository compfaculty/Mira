//! Explicitly registered, approval-required tools for a trusted host.
//! No model-supplied identifiers select executable code.
use super::*;
use crate::definition::MAX_POLICY_DURATION;
use std::future::Future;
use tokio::sync::{Semaphore, oneshot};

/// Implementations must be nonblocking. Decode strictly, check current
/// authority without side effects, and keep all work in the returned future.
/// Use the scoped run and input key for downstream idempotency. Recheck
/// permissions at the actual effect if it follows an await.
pub trait ApprovedTool {
    type Input;
    type Output;

    fn key(&self) -> JobKey;
    fn decode(&self, arguments: &[u8]) -> Result<Self::Input, JobError>;
    fn permitted(&self, run: &AgentRun, turn: &AgentTurn, input: &Self::Input) -> bool;
    fn execute(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
        input: &Self::Input,
    ) -> impl Future<Output = Result<Self::Output, JobError>> + Send;
    /// Validate the result against the request before encoding the durable receipt.
    fn receipt(&self, input: &Self::Input, output: &Self::Output) -> Result<Vec<u8>, JobError>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum ToolOutcome<T> {
    Completed(T),
    /// Cancellation or denial committed before dispatch.
    Revoked,
    /// Dispatch committed. Reconcile before advancing, even if no effect was observed.
    Interrupted,
    /// The handler exceeded its time bound. Also requires reconciliation.
    TimedOut,
}

/// One host registration. Share this instance across competing invocations.
pub struct ToolAdapter<T> {
    tool: T,
    key: JobKey,
    slots: Semaphore,
    timeout: Duration,
}

impl<T: ApprovedTool> ToolAdapter<T> {
    pub fn new(tool: T, concurrency: usize, timeout: Duration) -> Result<Self, JobError> {
        if !(1..=1024).contains(&concurrency) || timeout.is_zero() || timeout > MAX_POLICY_DURATION
        {
            return Err(JobError::InvalidPolicy);
        }
        Ok(Self {
            key: tool.key(),
            tool,
            slots: Semaphore::new(concurrency),
            timeout,
        })
    }

    /// Authorize execution and cancellation for this run and input. Sending or
    /// dropping the supervisor cancels. Never abandon a dispatch transaction.
    /// A busy adapter performs no writes, including cancellation. Retry a pending
    /// cancellation through cancel_pending under the host's admission limit.
    /// Once the handler returns, finish recording its result despite cancellation.
    pub async fn invoke(
        &self,
        store: &SurrealTurnStore,
        run: &AgentRun,
        key: &EnqueueKey,
        approval: &Approval<'_>,
        mut cancel: oneshot::Receiver<()>,
    ) -> Result<ToolOutcome<T::Output>, JobError> {
        let turn = approval.turn;
        if approval.run != run || turn.input_key != *key || turn.tool != self.key {
            return Err(JobError::InvalidPolicy);
        }
        turn.validate()?;
        let _slot = self.slots.try_acquire().map_err(|_| JobError::WorkerBusy)?;
        if !matches!(cancel.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
            store.cancel_matching(run, key, Some(turn)).await?;
            return Ok(ToolOutcome::Revoked);
        }
        let input = self.tool.decode(&turn.arguments)?;
        let Some(action) = store
            .dispatch_approved(run, key, approval, |scope, stored| {
                self.tool.permitted(scope, stored, &input)
            })
            .await?
        else {
            return Ok(ToolOutcome::Revoked);
        };
        // Do not even construct the handler until cancellation has been polled.
        let result = tokio::select! {
            biased;
            _ = &mut cancel => return Ok(ToolOutcome::Interrupted),
            _ = tokio::time::sleep(self.timeout) => return Ok(ToolOutcome::TimedOut),
            result = async {
                if !self.tool.permitted(run, &action, &input) {
                    return Ok(None);
                }
                self.tool.execute(run, key, &input).await.map(Some)
            } => result?,
        };
        let Some(output) = result else {
            return Ok(ToolOutcome::Interrupted);
        };
        let receipt = self.tool.receipt(&input, &output)?;
        store.complete(run, key, &receipt).await?;
        Ok(ToolOutcome::Completed(output))
    }
}

impl SurrealTurnStore {
    /// Host-authorized cancellation while waiting for a decision. A previously
    /// revoked turn is a successful replay. Dispatch and completion cannot be undone.
    pub async fn cancel_pending(&self, run: &AgentRun, key: &EnqueueKey) -> Result<(), JobError> {
        self.cancel_matching(run, key, None).await
    }

    async fn cancel_matching(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
        expected: Option<&AgentTurn>,
    ) -> Result<(), JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = async {
                    let (stored, protected) = read_with_mode(&tx, run, key)
                        .await?
                        .ok_or(JobError::NotFound)?;
                    if let Some(turn) = expected
                        && (*turn != stored.turn
                            || (stored.state == ActionState::Pending && !protected))
                    {
                        return Err(JobError::InvalidState.into());
                    }
                    match stored.state {
                        ActionState::Revoked => Ok(()),
                        ActionState::Pending => {
                            let phase = if protected {
                                "awaiting_approval"
                            } else {
                                "pending"
                            };
                            update(&tx, run.turn(key), phase, "revoked", None).await
                        }
                        _ => Err(JobError::InvalidState.into()),
                    }
                }
                .await;
                finish(tx, result).await
            })
            .await
    }
}
