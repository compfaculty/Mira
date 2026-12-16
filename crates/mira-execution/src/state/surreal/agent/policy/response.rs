//! Optional atomic response retention. Only the trusted adapter chooses the
//! request binding and validates the versioned response before use.
use super::*;

pub const AGENT_RESPONSE_SCHEMA_V1: &str =
    include_str!("../../../../../migrations/0005_agent_responses.surql");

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

impl SurrealTurnStore {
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
