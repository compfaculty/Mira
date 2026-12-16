//! Durable single-action turns for a trusted runtime. No provider types or model execution.
//! Bind scope and principal from authenticated host state before calling the store.

mod policy;
pub mod runtime;
pub use policy::*;

use super::{ResultInTx, SurrealJobStore, Tx, TxError, create, fetch, finish};
use crate::{Deduplication, EnqueueKey, JobError, JobKey, JobName, MAX_PAYLOAD_BYTES};
use std::time::Duration;
use surrealdb::{
    Surreal,
    engine::remote::ws::Client,
    types::{Array, Bytes, RecordId, SurrealValue, object},
};

pub const AGENT_SCHEMA_V1: &str = include_str!("../../../migrations/0003_agent_turns.surql");

/// Tenant, principal and run are separate record key components, never concatenated.
#[derive(PartialEq, Eq)]
pub struct AgentRun {
    tenant: EnqueueKey,
    principal: EnqueueKey,
    run: EnqueueKey,
}

impl AgentRun {
    pub fn new(tenant: &str, principal: &str, run: &str) -> Result<Self, JobError> {
        Ok(Self {
            tenant: EnqueueKey::new(tenant)?,
            principal: EnqueueKey::new(principal)?,
            run: EnqueueKey::new(run)?,
        })
    }

    pub fn scope(&self) -> [&str; 3] {
        [
            self.tenant.as_str(),
            self.principal.as_str(),
            self.run.as_str(),
        ]
    }

    fn head(&self) -> RecordId {
        RecordId::new("mira_agent_head", Array::from(self.scope().to_vec()))
    }

    fn turn(&self, key: &EnqueueKey) -> RecordId {
        let mut parts = self.scope().to_vec();
        parts.push(key.as_str());
        RecordId::new("mira_agent_turn", Array::from(parts))
    }
}

/// Immutable input and resulting checkpoint. Revision starts at one.
/// Use the full scoped run and input key for downstream idempotency.
#[derive(PartialEq, Eq)]
pub struct AgentTurn {
    pub input_key: EnqueueKey,
    pub revision: u32,
    pub payload: Vec<u8>,
    pub history: Vec<u8>,
    pub tool: JobKey,
    pub arguments: Vec<u8>,
}

impl AgentTurn {
    fn validate(&self) -> Result<(), JobError> {
        if self.revision == 0 || self.history.is_empty() {
            return Err(JobError::InvalidState);
        }
        if self
            .payload
            .len()
            .saturating_add(self.history.len())
            .saturating_add(self.arguments.len())
            > MAX_PAYLOAD_BYTES
        {
            return Err(JobError::PayloadTooLarge);
        }
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
pub enum ActionState {
    /// Includes turns waiting for a human decision.
    Pending,
    /// Dispatch committed. Reconcile with the destination before recording a result.
    Dispatched,
    Revoked,
    Completed(Vec<u8>),
}

pub struct StoredTurn {
    pub turn: AgentTurn,
    pub state: ActionState,
}

pub struct SurrealTurnStore {
    storage: SurrealJobStore,
}

impl SurrealTurnStore {
    /// The session is a trusted database worker, never an end-user session.
    pub fn new(db: &Surreal<Client>, timeout: Duration) -> Result<Self, JobError> {
        Ok(Self {
            storage: SurrealJobStore::new(db, timeout)?,
        })
    }

    /// Acknowledge only after commit. An identical replay never advances the head.
    pub async fn reserve(
        &self,
        run: &AgentRun,
        turn: &AgentTurn,
    ) -> Result<Deduplication<()>, JobError> {
        self.reserve_turn(run, turn, false).await
    }

    /// Only dispatch_approved can release this immutable turn.
    pub async fn reserve_for_approval(
        &self,
        run: &AgentRun,
        turn: &AgentTurn,
    ) -> Result<Deduplication<()>, JobError> {
        self.reserve_turn(run, turn, true).await
    }

    async fn reserve_turn(
        &self,
        run: &AgentRun,
        turn: &AgentTurn,
        approval: bool,
    ) -> Result<Deduplication<()>, JobError> {
        turn.validate()?;
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = reserve(&tx, run, turn, approval).await;
                finish(tx, result).await
            })
            .await
    }

    /// Look up a delivery before asking the model to process it again.
    pub async fn get(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
    ) -> Result<Option<StoredTurn>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = read(&tx, run, key).await;
                finish(tx, result).await
            })
            .await
    }

    /// Resume the last committed checkpoint for a known run.
    pub async fn latest(&self, run: &AgentRun) -> Result<Option<StoredTurn>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = latest(&tx, run).await;
                finish(tx, result).await
            })
            .await
    }

    /// Only the winning commit returns a dispatchable action. A denied grant
    /// permanently revokes this reservation. The synchronous policy must be
    /// side-effect free and nonblocking because transaction conflicts retry it.
    /// External policy changes are not part of this transaction. Recheck live
    /// authorization at the destination before executing any effect. A lost
    /// acknowledgement requires reconciliation, never an automatic resend.
    pub async fn dispatch(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
        permitted: impl Fn(&AgentRun, &AgentTurn) -> bool,
    ) -> Result<Option<AgentTurn>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = async {
                    let (stored, requires_approval) = read_with_mode(&tx, run, key)
                        .await?
                        .ok_or(JobError::NotFound)?;
                    if requires_approval || stored.state != ActionState::Pending {
                        return Err(JobError::InvalidState.into());
                    }
                    let allow = permitted(run, &stored.turn);
                    update(
                        &tx,
                        run.turn(key),
                        "pending",
                        if allow { "dispatched" } else { "revoked" },
                        None,
                    )
                    .await?;
                    Ok(allow.then_some(stored.turn))
                }
                .await;
                finish(tx, result).await
            })
            .await
    }

    /// Record a trusted destination receipt, including after a lost acknowledgement.
    pub async fn complete(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
        receipt: &[u8],
    ) -> Result<Deduplication<()>, JobError> {
        if receipt.len() > MAX_PAYLOAD_BYTES {
            return Err(JobError::PayloadTooLarge);
        }
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = async {
                    let stored = read(&tx, run, key).await?.ok_or(JobError::NotFound)?;
                    match stored.state {
                        ActionState::Completed(existing) if existing == receipt => {
                            Ok(Deduplication::Existing(()))
                        }
                        ActionState::Completed(_) => Err(JobError::IdempotencyConflict.into()),
                        ActionState::Dispatched => {
                            update(
                                &tx,
                                run.turn(key),
                                "dispatched",
                                "completed",
                                Some(Bytes::from(receipt.to_vec())),
                            )
                            .await?;
                            Ok(Deduplication::Inserted(()))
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

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Row {
    revision: u32,
    payload: Bytes,
    history: Bytes,
    tool_name: String,
    tool_version: u32,
    arguments: Bytes,
    phase: String,
    receipt: Option<Bytes>,
}

async fn read(tx: &Tx, run: &AgentRun, key: &EnqueueKey) -> ResultInTx<Option<StoredTurn>> {
    Ok(read_with_mode(tx, run, key)
        .await?
        .map(|(stored, _)| stored))
}

// Preserve the public lifecycle while enforcing the pending dispatch mode.
async fn read_with_mode(
    tx: &Tx,
    run: &AgentRun,
    key: &EnqueueKey,
) -> ResultInTx<Option<(StoredTurn, bool)>> {
    let row: Option<Row> = fetch(
        tx.query(
            "SELECT revision, payload, history, tool_name, tool_version, arguments,
                    phase, receipt FROM ONLY $turn",
        )
        .bind(("turn", run.turn(key))),
        0,
    )
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let turn = AgentTurn {
        input_key: key.clone(),
        revision: row.revision,
        payload: row.payload.to_vec(),
        history: row.history.to_vec(),
        tool: JobKey::new(JobName::new(&row.tool_name)?, row.tool_version)?,
        arguments: row.arguments.to_vec(),
    };
    turn.validate()?;
    let state = match (row.phase.as_str(), row.receipt) {
        ("awaiting_approval" | "pending", None) => ActionState::Pending,
        ("revoked", None) => ActionState::Revoked,
        ("dispatched", None) => ActionState::Dispatched,
        ("completed", Some(bytes)) if bytes.len() <= MAX_PAYLOAD_BYTES => {
            ActionState::Completed(bytes.to_vec())
        }
        _ => return Err(JobError::StoreUnavailable.into()),
    };
    Ok(Some((
        StoredTurn { turn, state },
        row.phase == "awaiting_approval",
    )))
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Head {
    revision: u32,
    input_key: String,
}

async fn latest(tx: &Tx, run: &AgentRun) -> ResultInTx<Option<StoredTurn>> {
    let head: Option<Head> = fetch(
        tx.query("SELECT revision, input_key FROM ONLY $head")
            .bind(("head", run.head())),
        0,
    )
    .await?;
    let Some(head) = head else {
        return Ok(None);
    };
    let stored = read(tx, run, &EnqueueKey::new(&head.input_key)?)
        .await?
        .filter(|s| s.turn.revision == head.revision)
        .ok_or(JobError::StoreUnavailable)?;
    Ok(Some(stored))
}

async fn reserve(
    tx: &Tx,
    run: &AgentRun,
    turn: &AgentTurn,
    approval: bool,
) -> ResultInTx<Deduplication<()>> {
    if let Some((existing, requires_approval)) = read_with_mode(tx, run, &turn.input_key).await? {
        let same_mode = existing.state != ActionState::Pending || approval == requires_approval;
        return if same_mode && existing.turn == *turn {
            Ok(Deduplication::Existing(()))
        } else {
            Err(JobError::IdempotencyConflict.into())
        };
    }
    let head = run.head();
    let previous = latest(tx, run).await?;
    let revision = match previous {
        None => 0,
        Some(StoredTurn {
            turn,
            state: ActionState::Completed(_) | ActionState::Revoked,
        }) => turn.revision,
        Some(_) => return Err(JobError::InvalidState.into()),
    };
    if revision.checked_add(1) != Some(turn.revision) {
        return Err(JobError::InvalidState.into());
    }
    let rows: Vec<RecordId> = if revision == 0 {
        let record = object! {
            id: head.clone(),
            revision: turn.revision,
            input_key: turn.input_key.as_str(),
        };
        fetch(
            tx.query("INSERT IGNORE INTO mira_agent_head $record RETURN VALUE id")
                .bind(("record", record)),
            0,
        )
        .await?
    } else {
        fetch(
            tx.query(
                "UPDATE $head SET input_key = $key, revision += 1
                 WHERE revision = $previous RETURN VALUE id",
            )
            .bind(("head", head.clone()))
            .bind(("key", turn.input_key.as_str().to_owned()))
            .bind(("previous", revision)),
            0,
        )
        .await?
    };
    if rows != [head] {
        return Err(TxError::Conflict);
    }
    create(
        tx,
        run.turn(&turn.input_key),
        object! {
            revision: turn.revision,
            payload: Bytes::from(turn.payload.clone()),
            history: Bytes::from(turn.history.clone()),
            tool_name: turn.tool.name().as_str(),
            tool_version: turn.tool.version(),
            arguments: Bytes::from(turn.arguments.clone()),
            phase: if approval { "awaiting_approval" } else { "pending" },
        },
    )
    .await?;
    Ok(Deduplication::Inserted(()))
}

async fn update(
    tx: &Tx,
    id: RecordId,
    before: &'static str,
    after: &'static str,
    receipt: Option<Bytes>,
) -> ResultInTx<()> {
    let rows: Vec<RecordId> = fetch(
        tx.query(
            "UPDATE $turn SET phase = $after, receipt = $receipt
             WHERE phase = $before RETURN VALUE id",
        )
        .bind(("turn", id.clone()))
        .bind(("after", after))
        .bind(("before", before))
        .bind(("receipt", receipt)),
        0,
    )
    .await?;
    if rows != [id] {
        return Err(TxError::Conflict);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_and_turn_limits_are_checked_before_storage() {
        assert!(AgentRun::new("", "p", "run").is_err());
        assert!(AgentRun::new("tenant", "two words", "run").is_err());
        assert!(AgentRun::new("tenant", "p", &"r".repeat(129)).is_err());
        let mut turn = AgentTurn {
            input_key: EnqueueKey::new("input").unwrap(),
            revision: 1,
            payload: vec![1],
            history: vec![0; MAX_PAYLOAD_BYTES - 2],
            tool: JobKey::new(JobName::new("double").unwrap(), 1).unwrap(),
            arguments: vec![21],
        };
        assert_eq!(turn.validate(), Ok(()));
        turn.payload.push(1);
        assert_eq!(turn.validate(), Err(JobError::PayloadTooLarge));
        turn.history.clear();
        assert_eq!(turn.validate(), Err(JobError::InvalidState));
        turn.history.push(0);
        turn.revision = 0;
        assert_eq!(turn.validate(), Err(JobError::InvalidState));
    }
}
