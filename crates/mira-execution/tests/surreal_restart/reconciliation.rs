use super::*;
use Reconciliation::{AlreadySettled, Settled, Unresolved};

fn scope() -> AgentRun {
    AgentRun::new("tenant", "operator", "lost").unwrap()
}

fn receipt() -> ProviderReceipt {
    ProviderReceipt {
        run: scope(),
        request: request("round"),
        binding: b"request".to_vec(),
        usage: USAGE,
        response: b"response".to_vec(),
    }
}

pub(super) async fn exercise(server: &Server) {
    let run = scope();
    let call = request("round");
    let key = &call.key;
    let store = connect(server).await;
    let other = connect(server).await;
    assert_eq!(
        store.reserve_request(&run, LIMITS, &call, b"request").await,
        Ok(Inserted(()))
    );
    let held = store.remaining(&run).await.unwrap();

    let wrong = AgentRun::new("other", "operator", "lost").unwrap();
    assert_eq!(
        store
            .reconcile_response(&wrong, key, async |_, _, _| panic!(
                "unknown scope must not trigger lookup"
            ))
            .await,
        Err(JobError::NotFound)
    );
    assert_eq!(
        store
            .reconcile_response(&run, key, async |_, _, _| Ok(None))
            .await,
        Ok(Unresolved)
    );
    assert_eq!(
        store
            .reconcile_response(&run, key, async |_, _, _| Err(JobError::StoreUnavailable))
            .await,
        Err(JobError::StoreUnavailable)
    );

    // Drop a caller while its receipt lookup is suspended.
    let (sent, started) = tokio::sync::oneshot::channel();
    tokio::select! {
        _ = store.reconcile_response(&run,key,async move |_,_,_| {
            sent.send(()).unwrap();
            pending().await
        }) => panic!("lookup should remain pending"),
        ready = started => ready.unwrap(),
    }
    let bounded =
        SurrealTurnStore::new(&server.runtime().await, Duration::from_millis(500)).unwrap();
    let entered = std::cell::Cell::new(false);
    assert_eq!(
        bounded
            .reconcile_response(&run, key, async |_, _, _| {
                entered.set(true);
                pending().await
            })
            .await,
        Err(JobError::StoreTimeout)
    );
    assert!(entered.get());

    for bad in [
        ProviderReceipt {
            run: wrong,
            ..receipt()
        },
        ProviderReceipt {
            request: request("other"),
            ..receipt()
        },
        ProviderReceipt {
            request: ProviderCall {
                profile: EnqueueKey::new("other").unwrap(),
                ..request("round")
            },
            ..receipt()
        },
        ProviderReceipt {
            request: ProviderCall {
                output_cap: 5,
                ..request("round")
            },
            ..receipt()
        },
        ProviderReceipt {
            binding: b"changed".to_vec(),
            ..receipt()
        },
    ] {
        assert_eq!(
            store
                .reconcile_response(&run, key, async move |_, _, _| Ok(Some(bad)))
                .await,
            Err(JobError::IdempotencyConflict)
        );
    }
    assert_eq!(
        store
            .reconcile_response(&run, key, async |_, _, _| Ok(Some(ProviderReceipt {
                usage: Usage {
                    credits: 8,
                    ..USAGE
                },
                ..receipt()
            })))
            .await,
        Err(JobError::InvalidPolicy)
    );
    assert!(store.remaining(&run).await.unwrap() == held);
    assert_eq!(
        other.reserve_request(&run, LIMITS, &call, b"request").await,
        Ok(Existing(()))
    );
    assert_eq!(
        other
            .reserve_request(&run, LIMITS, &request("next"), b"new")
            .await,
        Err(JobError::InvalidState)
    );

    // Both readers see the same pending snapshot. Only one refund commits.
    let ready = Barrier::new(2);
    let lookup = async |scope: &AgentRun, id: &EnqueueKey, profile: &EnqueueKey| {
        assert!(scope == &run && id == key && profile == &call.profile);
        ready.wait().await;
        Ok(Some(receipt()))
    };
    let results = tokio::join!(
        store.reconcile_response(&run, key, lookup),
        other.reconcile_response(&run, key, lookup)
    );
    assert!(
        matches!(
            results,
            (Ok(Settled), Ok(AlreadySettled)) | (Ok(AlreadySettled), Ok(Settled))
        ),
        "{results:?}"
    );
    let left = store.remaining(&run).await.unwrap().unwrap();
    assert_eq!((left.tokens, left.credits, left.calls), (10, 7, 1));
    assert!(left.pending.is_none());
    assert_eq!(
        store
            .recover_response(&run, &call, b"request")
            .await
            .unwrap()
            .bytes,
        b"response"
    );

    // A normal settlement wins while an inconsistent receipt is in flight.
    let next = request("next");
    store
        .reserve_request(&run, LIMITS, &next, b"request")
        .await
        .unwrap();
    let conflict = store
        .reconcile_response(&run, &next.key, async |_, _, _| {
            other
                .settle_response(&run, &next, b"request", USAGE, b"original")
                .await?;
            Ok(Some(ProviderReceipt {
                request: request("next"),
                ..receipt()
            }))
        })
        .await;
    assert_eq!(conflict, Err(JobError::IdempotencyConflict));
    assert_eq!(
        store
            .recover_response(&run, &next, b"request")
            .await
            .unwrap()
            .bytes,
        b"original"
    );
    assert_eq!(
        store
            .reconcile_response(&run, &next.key, async |_, _, _| panic!("no further lookup"))
            .await,
        Ok(AlreadySettled)
    );
}
