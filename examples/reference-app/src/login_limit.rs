use sha2::{Digest, Sha256};
use std::{future::Future, time::Duration};
use surrealdb::{
    Surreal,
    engine::remote::ws::Client,
    types::{QueryError, RecordId},
};
use tokio::{sync::Semaphore, time::sleep};

use crate::database::{self, HttpError, UNAVAILABLE};

pub(super) static IN_FLIGHT: Semaphore = Semaphore::const_new(8);
pub(super) const RETRY_AFTER: &str = "12";

// Each timestamp advances by one refill interval on admission. The window
// ahead of the database clock allows an idle budget to absorb a burst.
const RESERVE: &str = "
BEGIN;
LET $now = time::now();
LET $global_next = SELECT VALUE next_at FROM ONLY mira_login_budget:global;
IF $global_next = NONE { THROW 'login budget is not initialized' };
LET $user_next = (SELECT VALUE next_at FROM ONLY $bucket) ?? $now;
IF $global_next > $now + 700ms OR $user_next > $now + 48s {
    false
} ELSE {
    LET $global_base = IF $global_next > $now { $global_next } ELSE { $now };
    LET $user_base = IF $user_next > $now { $user_next } ELSE { $now };
    LET $global_write = UPDATE ONLY mira_login_budget:global SET next_at = $global_base + 100ms RETURN VALUE next_at;
    LET $user_write = UPSERT ONLY $bucket SET next_at = $user_base + 12s RETURN VALUE next_at;
    IF $global_write = NONE OR $user_write = NONE { THROW 'login budget could not be reserved' };
    true
};
COMMIT;";
const DECISION: usize = 5;

pub(super) async fn reserve(db: &Surreal<Client>, username: &str) -> Result<bool, HttpError> {
    let bucket = RecordId::new("mira_login_budget", i64::from(bucket_number(username)));
    database::request(retry_conflicts(|| {
        let bucket = bucket.clone();
        async move {
            let mut response = db.query(RESERVE).bind(("bucket", bucket)).await?;
            let errors = response.take_errors();
            if errors.is_empty() {
                return response.take::<Option<bool>>(DECISION);
            }
            check_transaction_errors(errors.into_values())?;
            Ok(None)
        }
    }))
    .await?
    .ok_or(UNAVAILABLE)
}

fn bucket_number(username: &str) -> u16 {
    // Use the same bounded set of buckets for registered and unknown names.
    let hash = Sha256::digest(username.as_bytes());
    u16::from_be_bytes([hash[0], hash[1]])
}

fn check_transaction_errors(
    errors: impl IntoIterator<Item = surrealdb::Error>,
) -> surrealdb::Result<()> {
    let mut conflict = None;
    for error in errors {
        match error.query_details() {
            Some(QueryError::TransactionConflict) => conflict = Some(error),
            Some(QueryError::NotExecuted | QueryError::Cancelled) => {}
            _ => return Err(error),
        }
    }
    conflict.map_or(Ok(()), Err)
}

async fn retry_conflicts<F: Future<Output = surrealdb::Result<Option<bool>>>>(
    mut attempt: impl FnMut() -> F,
) -> surrealdb::Result<Option<bool>> {
    for delay in [0, 2, 4, 8, 16, 32, 64] {
        if delay != 0 {
            sleep(Duration::from_millis(delay)).await;
        }
        match attempt().await {
            Err(error) if error.query_details() == Some(&QueryError::TransactionConflict) => {}
            result => return result,
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query_error(details: QueryError) -> surrealdb::Error {
        surrealdb::Error::query("synthetic query error".into(), details)
    }

    #[test]
    fn bucket_selection_is_stable_and_separates_fixture_users() {
        assert_eq!(bucket_number("alice"), 0x2bd8);
        assert_eq!(bucket_number("bob"), 0x81b6);
    }

    #[tokio::test]
    async fn uninitialized_client_fails_closed() {
        assert_eq!(reserve(&Surreal::init(), "alice").await, Err(UNAVAILABLE));
    }

    #[tokio::test]
    async fn retries_conflicts_with_cancelled_statements() {
        let mut attempts = 0;
        let decision = retry_conflicts(|| {
            attempts += 1;
            let first = attempts == 1;
            async move {
                if first {
                    check_transaction_errors([
                        query_error(QueryError::Cancelled),
                        query_error(QueryError::TransactionConflict),
                        query_error(QueryError::NotExecuted),
                    ])?;
                }
                Ok(Some(true))
            }
        })
        .await
        .unwrap();
        assert_eq!(decision, Some(true));
        assert_eq!(attempts, 2);
    }

    #[tokio::test]
    async fn unexpected_error_takes_precedence_over_conflict() {
        let mut attempts = 0;
        let error = retry_conflicts(|| {
            attempts += 1;
            async {
                check_transaction_errors([
                    query_error(QueryError::TransactionConflict),
                    surrealdb::Error::query("synthetic unexpected error".into(), None),
                ])?;
                Ok(Some(true))
            }
        })
        .await
        .unwrap_err();
        assert!(error.query_details().is_none());
        assert_eq!(attempts, 1);
    }

    #[tokio::test]
    async fn persistent_conflicts_never_admit_an_attempt() {
        let mut attempts = 0;
        let decision = retry_conflicts(|| {
            attempts += 1;
            async { Err(query_error(QueryError::TransactionConflict)) }
        })
        .await
        .unwrap();
        assert_eq!(decision, None);
        assert_eq!(attempts, 7);
    }
}
