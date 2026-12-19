//! The mock provider commits independently before the response stream is lost.
use super::*;
use crate::server::Server;
use mira_execution::{
    JobError,
    surreal::agent::{ProviderReceipt, Reconciliation},
};
use surrealdb::types::{Array, Bytes, RecordId, SurrealValue, object};

const LEDGER: &str = "fixture_provider";

fn run_id() -> AgentRun {
    AgentRun::new("fixture", "operator", "lost-stream").unwrap()
}

fn receipt_id(run: &AgentRun, key: &str, profile: &str) -> RecordId {
    let mut parts = run.scope().to_vec();
    parts.extend([key, profile]);
    RecordId::new("fixture_provider_receipt", Array::from(parts))
}

pub async fn interrupt(server: &Server, store: Arc<SurrealTurnStore>) {
    let ledger = server.owner().await;
    ledger.use_db(LEDGER).await.unwrap();
    ledger
        .query(
            "DEFINE USER observer ON DATABASE PASSWORD 'synthetic-receipt-reader' ROLES VIEWER;
        DEFINE TABLE fixture_provider_receipt SCHEMAFULL PERMISSIONS NONE;
        DEFINE FIELD binding ON fixture_provider_receipt TYPE bytes ASSERT bytes::len($value) <= 8192;
        DEFINE FIELD response ON fixture_provider_receipt TYPE bytes ASSERT bytes::len($value) <= 8192;
        DEFINE FIELD output_tokens ON fixture_provider_receipt TYPE int;",
        )
        .await
        .unwrap()
        .check()
        .unwrap();
    let admission = Admission::default();
    admission.bind(&run_id()).unwrap();
    admission.allow_probe("round").unwrap();
    let (model, mut control) = mock_model();
    let provider = DurableModel {
        model,
        store: store.clone(),
        admission: admission.clone(),
    };
    let (result, ()) = tokio::join!(provider.stream(request()), async {
        let sent = timeout(Duration::from_secs(4), control.next_request())
            .await
            .unwrap();
        let report = usage(&sent, 2);
        let chunks = vec![
            StreamChunk::Text("ok".into()),
            StreamChunk::Final(infinity_provider_protocol::FinalResponse {
                usage: Some(report),
            }),
        ];
        let fields = object! {
            binding: Bytes::from(serde_json::to_vec(&sent).unwrap()),
            response: Bytes::from(serde_json::to_vec(&(1u8,chunks)).unwrap()),
            output_tokens: report.output_tokens as u32,
        };
        ledger
            .query("CREATE $target CONTENT $fields")
            .bind(("target", receipt_id(&run_id(), "round", "offline-v1")))
            .bind(("fields", fields))
            .await
            .unwrap()
            .check()
            .unwrap();
        control.send_text("o");
        control.drop_stream();
    });
    assert!(result.is_err());
    for key in ["round", "another"] {
        admission.allow_probe(key).unwrap();
        assert!(provider.stream(request()).await.is_err());
        assert!(control.try_next_request().is_none());
    }
    let held = store.remaining(&run_id()).await.unwrap().unwrap();
    assert_eq!(held.pending.unwrap().as_str(), "round");
    assert_eq!(held.calls, 2);
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct FinalReceipt {
    id: RecordId,
    binding: Bytes,
    response: Bytes,
    output_tokens: u32,
}

impl FinalReceipt {
    fn verify(
        self,
        run: &AgentRun,
        key: &EnqueueKey,
        profile: &EnqueueKey,
    ) -> Result<ProviderReceipt, JobError> {
        if profile.as_str() != Prompt::Absent.profile()
            || self.id != receipt_id(run, key.as_str(), profile.as_str())
        {
            return Err(JobError::IdempotencyConflict);
        }
        if self.binding.len() > CONTEXT || self.response.len() > CONTEXT {
            return Err(JobError::PayloadTooLarge);
        }
        let mut original: CompletionRequest =
            serde_json::from_slice(&self.binding).map_err(|_| JobError::InvalidState)?;
        if !Prompt::Absent.accepts(run, &original) {
            return Err(JobError::InvalidState);
        }
        let (input, cap) = bounds(&mut original).map_err(|_| JobError::InvalidState)?;
        if serde_json::to_vec(&original).map_err(|_| JobError::InvalidState)? != self.binding[..]
            || u64::from(self.output_tokens) > cap
        {
            return Err(JobError::InvalidState);
        }
        let cost = Charge {
            input_tokens: input as u32,
            output_tokens: self.output_tokens,
            credits: input as u32 + 2 * self.output_tokens,
        };
        // Validate every chunk and the final usage before making it immutable.
        drop(decode(&self.response, cost, input, cap).map_err(|_| JobError::InvalidState)?);
        let [tenant, principal, id] = run.scope();
        Ok(ProviderReceipt {
            run: AgentRun::new(tenant, principal, id)?,
            request: terms(key.clone(), input, cap, Prompt::Absent),
            binding: self.binding.to_vec(),
            usage: cost,
            response: self.response.to_vec(),
        })
    }
}

pub async fn reconcile(server: &Server, store: Arc<SurrealTurnStore>) {
    let db = server
        .database_session(LEDGER, "observer", "synthetic-receipt-reader")
        .await;
    let key = EnqueueKey::new("round").unwrap();
    let run = run_id();
    let held = store.remaining(&run).await.unwrap().unwrap();
    assert!(held.pending.as_ref() == Some(&key));
    // Denied writes can return an empty result. Verify the committed state
    // independently using the fixture owner.
    let target = receipt_id(&run, key.as_str(), "offline-v1");
    let writes: Vec<RecordId> = db
        .query("UPDATE $target SET output_tokens = 1 RETURN VALUE id")
        .bind(("target", target.clone()))
        .await
        .unwrap()
        .check()
        .unwrap()
        .take(0)
        .unwrap();
    assert!(writes.is_empty());
    let owner = server.owner().await;
    owner.use_db(LEDGER).await.unwrap();
    let output: Option<u32> = owner
        .query("SELECT VALUE output_tokens FROM ONLY $target")
        .bind(("target", target))
        .await
        .unwrap()
        .check()
        .unwrap()
        .take(0)
        .unwrap();
    assert_eq!(output, Some(2));
    drop(owner);
    let status = store
        .reconcile_response(&run, &key, async |scope, key, profile| {
            let record: Option<FinalReceipt> = db
                .query("SELECT id, binding, response, output_tokens FROM ONLY $id")
                .bind(("id", receipt_id(scope, key.as_str(), profile.as_str())))
                .await
                .and_then(|result| result.check())
                .and_then(|mut result| result.take(0))
                .map_err(|_| JobError::StoreUnavailable)?;
            record
                .map(|row| row.verify(scope, key, profile))
                .transpose()
        })
        .await
        .unwrap();
    assert_eq!(status, Reconciliation::Settled);
    let left = store.remaining(&run).await.unwrap().unwrap();
    assert!(
        left.pending.is_none(),
        "provider receipt must resolve the pending hold after restart"
    );
    assert_eq!(
        (left.tokens, left.credits, left.calls),
        (held.tokens + 2, held.credits + 4, held.calls)
    );
}

pub async fn replay(store: Arc<SurrealTurnStore>) {
    let run = run_id();
    let key = EnqueueKey::new("round").unwrap();
    let before = store.remaining(&run).await.unwrap();
    assert_eq!(
        store
            .reconcile_response(&run, &key, async |_, _, _| panic!(
                "settled calls must skip lookup"
            ))
            .await,
        Ok(Reconciliation::AlreadySettled)
    );
    let admission = Admission::default();
    admission.bind(&run).unwrap();
    admission.allow_probe(key.as_str()).unwrap();
    let model = ReplayModel {
        store: store.clone(),
        admission,
    };
    let mut response = model.stream(request()).await.unwrap();
    assert!(matches!(response.next().await,Some(Ok(StreamChunk::Text(text))) if text=="ok"));
    assert!(matches!(
        response.next().await,
        Some(Ok(StreamChunk::Final(_)))
    ));
    assert!(response.next().await.is_none());
    assert!(store.remaining(&run).await.unwrap() == before);
}

#[test]
fn invalid_provider_receipts_never_become_settlement_evidence() {
    let key = EnqueueKey::new("round").unwrap();
    let profile = EnqueueKey::new("offline-v1").unwrap();
    let verify = |receipt: FinalReceipt| receipt.verify(&run_id(), &key, &profile);
    let receipt_for = |request: CompletionRequest| {
        let chunks = [
            StreamChunk::Text("ok".into()),
            StreamChunk::Final(infinity_provider_protocol::FinalResponse {
                usage: Some(usage(&request, 2)),
            }),
        ];
        FinalReceipt {
            id: receipt_id(&run_id(), "round", "offline-v1"),
            binding: Bytes::from(serde_json::to_vec(&request).unwrap()),
            response: Bytes::from(serde_json::to_vec(&(1u8, chunks)).unwrap()),
            output_tokens: 2,
        }
    };
    let receipt = || receipt_for(request());
    assert!(verify(receipt()).is_ok());
    assert!(matches!(
        verify(FinalReceipt {
            id: receipt_id(&run_id(), "wrong", "offline-v1"),
            ..receipt()
        }),
        Err(JobError::IdempotencyConflict)
    ));
    // A self-consistent receipt cannot install a prompt on a prompt-free profile.
    let mut injected = request();
    injected.preamble = Some(DOUBLE_V1.into());
    for invalid in [
        receipt_for(injected),
        FinalReceipt {
            binding: Bytes::from(vec![0]),
            ..receipt()
        },
        FinalReceipt {
            response: Bytes::from(vec![0]),
            ..receipt()
        },
        FinalReceipt {
            output_tokens: 1,
            ..receipt()
        },
        FinalReceipt {
            output_tokens: u32::MAX,
            ..receipt()
        },
    ] {
        assert!(matches!(verify(invalid), Err(JobError::InvalidState)));
    }
    assert!(matches!(
        verify(FinalReceipt {
            response: Bytes::from(vec![0; CONTEXT + 1]),
            ..receipt()
        }),
        Err(JobError::PayloadTooLarge)
    ));
}
