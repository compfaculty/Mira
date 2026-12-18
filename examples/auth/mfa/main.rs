//! A password session may enroll. The vault requires a completed second factor.
#![forbid(unsafe_code)]
use axum::{Router, extract::State, routing::get};
use mira_auth_cookbook::{DENIED, Db, HttpError, Mode, User, rows, run};
use mira_example_support::profile;
use surrealdb::types::RecordId;

async fn vault(
    State(db): State<Db>,
    User(owner): User,
    req: axum::extract::Request,
) -> Result<&'static str, HttpError> {
    // User already checks expiry, pending state and the active enrollment.
    // Match the same cookie, even if a new login replaced the old one.
    let hash = mira_example_support::session_digest(&req)?;
    let ids: Vec<RecordId> = rows(
        db.query(
            "SELECT VALUE id FROM mira_session WHERE owner=$owner AND token_hash=$hash
        AND expires_at > time::now() AND pending_attempts=NONE AND totp_enrollment_id!=NONE",
        )
        .bind(("owner", owner))
        .bind(("hash", hash)),
        0,
    )
    .await?;
    if ids.len() != 1 {
        return Err(DENIED);
    }
    Ok("vault unlocked")
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    run("mira_mfa", Mode::TwoFactor, &[], |db, accounts| {
        Ok(Router::new()
            .route("/me", get(profile))
            .route("/vault", get(vault))
            .with_state(db)
            .merge(accounts))
    })
    .await
}
