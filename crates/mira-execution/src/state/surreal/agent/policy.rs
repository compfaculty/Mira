//! Trusted host policy. Never accept limits, prices, grant metadata or scope from a model.
mod response;
pub use response::*;

use super::super::row::datetime;
use super::*;
use std::time::SystemTime;

pub const AGENT_POLICY_SCHEMA_V1: &str =
    include_str!("../../../../migrations/0004_agent_policy.surql");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunLimits {
    pub tokens: u32,
    pub credits: u32,
    pub calls: u32,
}

pub struct ProviderCall {
    pub key: EnqueueKey,
    /// Stable identity of the host's provider, model and pricing policy.
    pub profile: EnqueueKey,
    pub input_tokens: u32,
    pub output_cap: u32,
    pub credit_cap: u32,
}

impl ProviderCall {
    fn reserved_tokens(&self) -> Result<u32, JobError> {
        if self.input_tokens == 0 || self.output_cap == 0 || self.credit_cap == 0 {
            return Err(JobError::InvalidPolicy);
        }
        self.input_tokens
            .checked_add(self.output_cap)
            .ok_or(JobError::LimitExceeded)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub credits: u32,
}

#[derive(PartialEq, Eq)]
pub struct Remaining {
    pub tokens: u32,
    pub credits: u32,
    pub calls: u32,
    pub pending: Option<EnqueueKey>,
}

/// An authenticated human decision supplied by the host. The turn includes
/// the input identity, versioned tool and exact approved argument bytes.
pub struct Approval<'a> {
    pub run: &'a AgentRun,
    pub turn: &'a AgentTurn,
    pub nonce: &'a EnqueueKey,
    pub expires: SystemTime,
}

impl AgentRun {
    fn policy_id(&self, table: &'static str, key: Option<&EnqueueKey>) -> RecordId {
        let mut parts = self.scope().to_vec();
        if let Some(key) = key {
            parts.push(key.as_str());
        }
        RecordId::new(table, Array::from(parts))
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Budget {
    token_limit: u32,
    credit_limit: u32,
    call_limit: u32,
    tokens: u32,
    credits: u32,
    calls: u32,
    pending: Option<String>,
}

impl Budget {
    fn remaining(&self) -> Result<Remaining, JobError> {
        Ok(Remaining {
            tokens: self.tokens,
            credits: self.credits,
            calls: self
                .call_limit
                .checked_sub(self.calls)
                .ok_or(JobError::InvalidState)?,
            pending: self.pending.as_deref().map(EnqueueKey::new).transpose()?,
        })
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Call {
    profile: String,
    input_tokens: u32,
    output_cap: u32,
    credit_cap: u32,
    output_tokens: Option<u32>,
    charged: Option<u32>,
    request_binding: Option<Bytes>,
}

impl Call {
    fn binding(&self) -> Option<&[u8]> {
        self.request_binding.as_ref().map(|bytes| &bytes[..])
    }

    fn matches(&self, request: &ProviderCall) -> bool {
        self.profile == request.profile.as_str()
            && self.input_tokens == request.input_tokens
            && self.output_cap == request.output_cap
            && self.credit_cap == request.credit_cap
    }
}

async fn budget(tx: &Tx, id: &RecordId) -> ResultInTx<Option<Budget>> {
    fetch(
        tx.query(
            "SELECT token_limit, credit_limit, call_limit, tokens, credits, calls, pending
            FROM ONLY $account",
        )
        .bind(("account", id.clone())),
        0,
    )
    .await
}

async fn call(tx: &Tx, id: &RecordId) -> ResultInTx<Option<Call>> {
    fetch(
        tx.query(
            "SELECT profile, input_tokens, output_cap, credit_cap, output_tokens, charged, request_binding
            FROM ONLY $request",
        )
        .bind(("request", id.clone())),
        0,
    )
    .await
}

impl SurrealTurnStore {
    pub async fn remaining(&self, run: &AgentRun) -> Result<Option<Remaining>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = budget(&tx, &run.policy_id("mira_agent_budget", None)).await;
                Ok(finish(tx, result)
                    .await?
                    .map(|b| b.remaining())
                    .transpose()?)
            })
            .await
    }

    /// Only Inserted admits a single request. Existing never permits a resend.
    pub async fn reserve_call(
        &self,
        run: &AgentRun,
        limits: RunLimits,
        request: &ProviderCall,
    ) -> Result<Deduplication<()>, JobError> {
        self.reserve_bound(run, limits, request, None).await
    }

    /// Reserve a recoverable call. Only Inserted permits a single provider send.
    /// Bind the normalized request before dispatch, including the model settings.
    pub async fn reserve_request(
        &self,
        run: &AgentRun,
        limits: RunLimits,
        request: &ProviderCall,
        binding: &[u8],
    ) -> Result<Deduplication<()>, JobError> {
        response::validate_binding(binding)?;
        self.reserve_bound(run, limits, request, Some(binding))
            .await
    }

    async fn reserve_bound(
        &self,
        run: &AgentRun,
        limits: RunLimits,
        request: &ProviderCall,
        binding: Option<&[u8]>,
    ) -> Result<Deduplication<()>, JobError> {
        let tokens = request.reserved_tokens()?;
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = admit(&tx, run, limits, request, tokens, binding).await;
                finish(tx, result).await
            })
            .await
    }

    /// Reconcile a trusted, complete usage report. Missing reports leave the run blocked.
    pub async fn settle_call(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
        usage: Usage,
    ) -> Result<Deduplication<()>, JobError> {
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = settle(&tx, run, key, usage, None).await;
                finish(tx, result).await
            })
            .await
    }

    /// The current grant is checked independently of the approval. As with
    /// dispatch, the callback must be nonblocking and safe to retry.
    pub async fn dispatch_approved(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
        approval: &Approval<'_>,
        permitted: impl Fn(&AgentRun, &AgentTurn) -> bool,
    ) -> Result<Option<AgentTurn>, JobError> {
        if approval.run != run || approval.turn.input_key != *key {
            return Err(JobError::InvalidPolicy);
        }
        let expires = datetime(approval.expires)?;
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = async {
                    let (stored, requires_approval) = read_with_mode(&tx, run, key)
                        .await?
                        .ok_or(JobError::NotFound)?;
                    if !requires_approval || stored.turn != *approval.turn {
                        return Err(JobError::InvalidState.into());
                    }
                    if !permitted(run, &stored.turn) {
                        update(&tx, run.turn(key), "awaiting_approval", "revoked", None).await?;
                        return Ok(None);
                    }
                    let id = run.policy_id("mira_agent_consumption", Some(approval.nonce));
                    let record =
                        object! { id: id.clone(), input_key: key.as_str(), expires: expires };
                    let rows: Vec<RecordId> = fetch(
                        tx.query(
                            "INSERT IGNORE INTO mira_agent_consumption $record RETURN VALUE id",
                        )
                        .bind(("record", record)),
                        0,
                    )
                    .await?;
                    if rows != [id] {
                        return Err(JobError::IdempotencyConflict.into());
                    }
                    let turn = run.turn(key);
                    let rows: Vec<RecordId> = fetch(
                        tx.query(
                            "UPDATE $turn SET phase = 'dispatched'
                             WHERE phase = 'awaiting_approval' AND time::now() < $expiry
                             RETURN VALUE id",
                        )
                        .bind(("turn", turn.clone()))
                        .bind(("expiry", expires)),
                        0,
                    )
                    .await?;
                    if rows != [turn] {
                        return Err(JobError::InvalidState.into());
                    }
                    Ok(Some(stored.turn))
                }
                .await;
                finish(tx, result).await
            })
            .await
    }
}

async fn admit(
    tx: &Tx,
    run: &AgentRun,
    limits: RunLimits,
    request: &ProviderCall,
    tokens: u32,
    binding: Option<&[u8]>,
) -> ResultInTx<Deduplication<()>> {
    let account = run.policy_id("mira_agent_budget", None);
    let id = run.policy_id("mira_agent_call", Some(&request.key));
    let current = budget(tx, &account).await?;
    if current.as_ref().is_some_and(|b| {
        (b.token_limit, b.credit_limit, b.call_limit)
            != (limits.tokens, limits.credits, limits.calls)
    }) {
        return Err(JobError::InvalidPolicy.into());
    }
    if let Some(old) = call(tx, &id).await? {
        return if current.is_some() && old.matches(request) && old.binding() == binding {
            Ok(Deduplication::Existing(()))
        } else {
            Err(JobError::IdempotencyConflict.into())
        };
    }
    let left = match &current {
        Some(b) => b.remaining()?,
        None => Remaining {
            tokens: limits.tokens,
            credits: limits.credits,
            calls: limits.calls,
            pending: None,
        },
    };
    if left.pending.is_some() {
        return Err(JobError::InvalidState.into());
    }
    if left.calls == 0 || tokens > left.tokens || request.credit_cap > left.credits {
        return Err(JobError::LimitExceeded.into());
    }
    let rows: Vec<RecordId> = if let Some(b) = current {
        fetch(
            tx.query(
                "UPDATE $account SET tokens -= $amount, credits -= $price,
                    calls += 1, pending = $key
                 WHERE calls = $previous AND pending = NONE RETURN VALUE id",
            )
            .bind(("account", account.clone()))
            .bind(("amount", tokens))
            .bind(("price", request.credit_cap))
            .bind(("key", request.key.as_str().to_owned()))
            .bind(("previous", b.calls)),
            0,
        )
        .await?
    } else {
        let record = object! {
            id: account.clone(),
            token_limit: limits.tokens,
            credit_limit: limits.credits,
            call_limit: limits.calls,
            tokens: left.tokens - tokens,
            credits: left.credits - request.credit_cap,
            calls: 1u32,
            pending: request.key.as_str(),
        };
        fetch(
            tx.query("INSERT IGNORE INTO mira_agent_budget $record RETURN VALUE id")
                .bind(("record", record)),
            0,
        )
        .await?
    };
    if rows != [account] {
        return Err(TxError::Conflict);
    }
    create(
        tx,
        id.clone(),
        object! {
            profile: request.profile.as_str(),
            input_tokens: request.input_tokens,
            output_cap: request.output_cap,
            credit_cap: request.credit_cap,
        },
    )
    .await?;
    if let Some(binding) = binding {
        // Verify the server retained the binding before releasing admission.
        let saved: Vec<Bytes> = fetch(
            tx.query("UPDATE $target SET request_binding = $binding RETURN VALUE request_binding")
                .bind(("target", id))
                .bind(("binding", Bytes::from(binding.to_vec()))),
            0,
        )
        .await?;
        if !matches!(saved.as_slice(), [value] if &value[..] == binding) {
            return Err(JobError::StoreUnavailable.into());
        }
    }
    Ok(Deduplication::Inserted(()))
}

async fn settle(
    tx: &Tx,
    run: &AgentRun,
    key: &EnqueueKey,
    usage: Usage,
    request: Option<(&ProviderCall, &[u8])>,
) -> ResultInTx<Deduplication<()>> {
    let id = run.policy_id("mira_agent_call", Some(key));
    let old = call(tx, &id).await?.ok_or(JobError::NotFound)?;
    if request.map(|(_, binding)| binding) != old.binding()
        || request.is_some_and(|(request, _)| !old.matches(request))
    {
        return Err(JobError::IdempotencyConflict.into());
    }
    if old.output_tokens.is_some() || old.charged.is_some() {
        return if old.input_tokens == usage.input_tokens
            && old.output_tokens == Some(usage.output_tokens)
            && old.charged == Some(usage.credits)
        {
            Ok(Deduplication::Existing(()))
        } else {
            Err(JobError::IdempotencyConflict.into())
        };
    }
    if usage.input_tokens != old.input_tokens
        || usage.output_tokens == 0
        || usage.output_tokens > old.output_cap
        || usage.credits == 0
        || usage.credits > old.credit_cap
    {
        return Err(JobError::InvalidPolicy.into());
    }
    let account = run.policy_id("mira_agent_budget", None);
    let rows: Vec<RecordId> = fetch(
        tx.query(
            "UPDATE $account SET tokens += $unused, credits += $refund,
                pending = NONE WHERE pending = $key RETURN VALUE id",
        )
        .bind(("account", account.clone()))
        .bind(("unused", old.output_cap - usage.output_tokens))
        .bind(("refund", old.credit_cap - usage.credits))
        .bind(("key", key.as_str().to_owned())),
        0,
    )
    .await?;
    if rows != [account] {
        return Err(TxError::Conflict);
    }
    let rows: Vec<RecordId> = fetch(
        tx.query(
            "UPDATE $request SET output_tokens = $used, charged = $price
            WHERE output_tokens = NONE AND charged = NONE RETURN VALUE id",
        )
        .bind(("request", id.clone()))
        .bind(("used", usage.output_tokens))
        .bind(("price", usage.credits)),
        0,
    )
    .await?;
    if rows != [id] {
        return Err(TxError::Conflict);
    }
    Ok(Deduplication::Inserted(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_requires_positive_bounds_and_checked_token_sum() {
        let mut request = ProviderCall {
            key: EnqueueKey::new("call").unwrap(),
            profile: EnqueueKey::new("fixture").unwrap(),
            input_tokens: u32::MAX - 1,
            output_cap: 1,
            credit_cap: 1,
        };
        assert_eq!(request.reserved_tokens(), Ok(u32::MAX));
        request.output_cap = 2;
        assert_eq!(request.reserved_tokens(), Err(JobError::LimitExceeded));
        for (input, output, credits) in [(0, 1, 1), (1, 0, 1), (1, 1, 0)] {
            request.input_tokens = input;
            request.output_cap = output;
            request.credit_cap = credits;
            assert_eq!(request.reserved_tokens(), Err(JobError::InvalidPolicy));
        }
    }
}
