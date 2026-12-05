use sha2::{Digest, Sha256};
use std::time::Duration;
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
    // Use the same bounded set of buckets for registered and unknown names.
    let hash = Sha256::digest(username.as_bytes());
    let bucket = RecordId::new(
        "mira_login_budget",
        u16::from_be_bytes([hash[0], hash[1]]) as i64,
    );
    database::request(async {
        for delay in [0, 2, 4, 8, 16, 32, 64] {
            if delay != 0 {
                sleep(Duration::from_millis(delay)).await;
            }
            let mut response = db.query(RESERVE).bind(("bucket", bucket.clone())).await?;
            let errors = response.take_errors();
            if errors.is_empty() {
                return response.take::<Option<bool>>(DECISION);
            }
            let mut conflict = false;
            for error in errors.into_values() {
                match error.query_details() {
                    Some(QueryError::TransactionConflict) => conflict = true,
                    Some(QueryError::NotExecuted | QueryError::Cancelled) => {}
                    _ => return Err(error),
                }
            }
            if !conflict {
                return Ok(None);
            }
        }
        Ok(None)
    })
    .await?
    .ok_or(UNAVAILABLE)
}
