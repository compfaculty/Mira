//! Optional atomic response retention. Only the trusted adapter chooses the
//! request binding and validates the versioned response before use.
use super::*;

pub const AGENT_RESPONSE_SCHEMA_V1: &str =
    include_str!("../../../../../migrations/0005_agent_responses.surql");

/// A complete final receipt authenticated and validated by the host adapter.
/// Preserve the source identity, normalized binding and original call terms.
pub struct ProviderReceipt {
    pub run: AgentRun,
    pub request: ProviderCall,
    pub binding: Vec<u8>,
    pub usage: Usage,
    pub response: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconciliation {
    /// No conclusive evidence. Do not release the hold or issue another request.
    Unresolved,
    /// This invocation committed the receipt.
    Settled,
    /// Another invocation already committed the response.
    AlreadySettled,
}

/// Opaque provider data. Never deserialize it as a grant or a dispatch receipt.
pub struct SettledResponse {
    pub usage: Usage,
    pub bytes: Vec<u8>,
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct ResponseRow {
    response: Bytes,
}

pub(super) fn validate_binding(binding: &[u8]) -> Result<(), JobError> {
    if binding.is_empty() {
        return Err(JobError::InvalidState);
    }
    if binding.len() >= MAX_PAYLOAD_BYTES {
        return Err(JobError::PayloadTooLarge);
    }
    Ok(())
}

fn validate(binding: &[u8], response: &[u8]) -> Result<(), JobError> {
    validate_binding(binding)?;
    if response.is_empty() {
        return Err(JobError::InvalidState);
    }
    if binding.len().saturating_add(response.len()) > MAX_PAYLOAD_BYTES {
        return Err(JobError::PayloadTooLarge);
    }
    Ok(())
}

async fn retained(tx: &Tx, id: RecordId, binding: &[u8]) -> ResultInTx<Vec<u8>> {
    let row: Option<ResponseRow> = fetch(
        tx.query("SELECT response FROM ONLY $target")
            .bind(("target", id)),
        0,
    )
    .await?;
    let row = row.ok_or(JobError::NotFound)?;
    validate(binding, &row.response)?;
    Ok(row.response.to_vec())
}

// Read the scoped pending profile before any external I/O. A settled call
// must have a retained response, even when its acknowledgement was lost.
async fn pending_profile(
    tx: &Tx,
    run: &AgentRun,
    key: &EnqueueKey,
) -> ResultInTx<Option<EnqueueKey>> {
    let old = call(tx, &run.policy_id("mira_agent_call", Some(key)))
        .await?
        .ok_or(JobError::NotFound)?;
    let binding = old.binding().ok_or(JobError::InvalidState)?;
    validate_binding(binding)?;
    match (old.output_tokens, old.charged) {
        (Some(_), Some(_)) => {
            retained(tx, run.policy_id("mira_agent_response", Some(key)), binding).await?;
            Ok(None)
        }
        (None, None) => {
            let account = budget(tx, &run.policy_id("mira_agent_budget", None))
                .await?
                .ok_or(JobError::InvalidState)?;
            if account.pending.as_deref() != Some(key.as_str()) {
                return Err(JobError::InvalidState.into());
            }
            Ok(Some(EnqueueKey::new(&old.profile)?))
        }
        _ => Err(JobError::InvalidState.into()),
    }
}

impl SurrealTurnStore {
    /// Authorize the scoped operation first. Lookup must only read independently
    /// authenticated evidence for (run, key, profile), never submit a generation.
    /// Validate the complete response and price before returning a receipt.
    /// The callback runs at most once outside transaction retries. A timeout
    /// can race a committed settlement, so retry reconciliation with the same key.
    pub async fn reconcile_response(
        &self,
        run: &AgentRun,
        key: &EnqueueKey,
        lookup: impl AsyncFnOnce(
            &AgentRun,
            &EnqueueKey,
            &EnqueueKey,
        ) -> Result<Option<ProviderReceipt>, JobError>,
    ) -> Result<Reconciliation, JobError> {
        tokio::time::timeout(self.storage.operation_timeout, async {
            let profile = self
                .storage
                .retry(|| async {
                    let tx = self.storage.db.clone().begin().await?;
                    let result = pending_profile(&tx, run, key).await;
                    finish(tx, result).await
                })
                .await?;
            let Some(profile) = profile else {
                return Ok(Reconciliation::AlreadySettled);
            };
            let Some(receipt) = lookup(run, key, &profile).await? else {
                return Ok(Reconciliation::Unresolved);
            };
            if receipt.run != *run
                || receipt.request.key != *key
                || receipt.request.profile != profile
            {
                return Err(JobError::IdempotencyConflict);
            }
            match self
                .settle_response(
                    run,
                    &receipt.request,
                    &receipt.binding,
                    receipt.usage,
                    &receipt.response,
                )
                .await?
            {
                Deduplication::Inserted(()) => Ok(Reconciliation::Settled),
                Deduplication::Existing(()) => Ok(Reconciliation::AlreadySettled),
            }
        })
        .await
        .map_err(|_| JobError::StoreTimeout)?
    }

    /// Atomically settle verified usage and save the corresponding response.
    /// Use a stable, nonempty binding covering the full normalized request.
    /// Never attach a replacement response to a usage-only settlement.
    pub async fn settle_response(
        &self,
        run: &AgentRun,
        request: &ProviderCall,
        binding: &[u8],
        usage: Usage,
        response: &[u8],
    ) -> Result<Deduplication<()>, JobError> {
        validate(binding, response)?;
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = async {
                    let id = run.policy_id("mira_agent_response", Some(&request.key));
                    let status =
                        settle(&tx, run, &request.key, usage, Some((request, binding))).await?;
                    match status {
                        Deduplication::Inserted(()) => {
                            create(
                                &tx,
                                id,
                                object! {
                                    response: Bytes::from(response.to_vec()),
                                },
                            )
                            .await?;
                        }
                        Deduplication::Existing(()) => {
                            if retained(&tx, id, binding).await? != response {
                                return Err(JobError::IdempotencyConflict.into());
                            }
                        }
                    }
                    Ok(status)
                }
                .await;
                finish(tx, result).await
            })
            .await
    }

    /// Read only. Missing or conflicting evidence never permits a provider call.
    pub async fn recover_response(
        &self,
        run: &AgentRun,
        request: &ProviderCall,
        binding: &[u8],
    ) -> Result<SettledResponse, JobError> {
        validate_binding(binding)?;
        self.storage
            .retry(|| async {
                let tx = self.storage.db.clone().begin().await?;
                let result = async {
                    let old = call(&tx, &run.policy_id("mira_agent_call", Some(&request.key)))
                        .await?
                        .ok_or(JobError::NotFound)?;
                    if !old.matches(request) || old.binding() != Some(binding) {
                        return Err(JobError::IdempotencyConflict.into());
                    }
                    let usage = Usage {
                        input_tokens: old.input_tokens,
                        output_tokens: old.output_tokens.ok_or(JobError::InvalidState)?,
                        credits: old.charged.ok_or(JobError::InvalidState)?,
                    };
                    let bytes = retained(
                        &tx,
                        run.policy_id("mira_agent_response", Some(&request.key)),
                        binding,
                    )
                    .await?;
                    Ok(SettledResponse { usage, bytes })
                }
                .await;
                finish(tx, result).await
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_and_binding_share_a_nonempty_bounded_envelope() {
        let payload = vec![1; MAX_PAYLOAD_BYTES - 1];
        assert_eq!(validate(b"x", &payload), Ok(()));
        assert_eq!(validate(b"xx", &payload), Err(JobError::PayloadTooLarge));
        assert_eq!(validate(b"", &payload), Err(JobError::InvalidState));
        assert_eq!(validate(b"x", b""), Err(JobError::InvalidState));
    }
}
