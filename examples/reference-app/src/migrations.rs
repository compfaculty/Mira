use std::{io, time::Duration};

use surrealdb::{
    opt::auth::Database,
    types::{RecordId, Value},
};
use tokio::time::timeout;

use crate::{
    DATABASE,
    database::{connect, required_env},
};

const MIGRATIONS: &[(&str, &str)] = &[
    (
        "0001_readiness",
        include_str!("../migrations/0001_readiness.surql"),
    ),
    ("0002_items", include_str!("../migrations/0002_items.surql")),
    (
        "0003_sessions",
        include_str!("../migrations/0003_sessions.surql"),
    ),
    (
        "0004_totp_enrollment",
        include_str!("../migrations/0004_totp_enrollment.surql"),
    ),
    (
        "0005_totp_sign_in",
        include_str!("../migrations/0005_totp_sign_in.surql"),
    ),
    (
        "0006_recovery_codes",
        include_str!("../migrations/0006_recovery_codes.surql"),
    ),
    (
        "0007_factor_reset",
        include_str!("../migrations/0007_factor_reset.surql"),
    ),
    (
        "0008_admin_policy",
        include_str!("../migrations/0008_admin_policy.surql"),
    ),
    (
        "0009_login_rate_limit",
        include_str!("../migrations/0009_login_rate_limit.surql"),
    ),
    (
        "0010_admin_audit",
        include_str!("../migrations/0010_admin_audit.surql"),
    ),
];

pub(super) async fn run() -> io::Result<()> {
    let mut db = connect(Database {
        namespace: DATABASE.into(),
        database: DATABASE.into(),
        username: required_env("MIRA_REFERENCE_MIGRATION_USER")?,
        password: required_env("MIRA_REFERENCE_MIGRATION_PASSWORD")?,
    })
    .await?;

    timeout(Duration::from_secs(10), async {
        db.query("DEFINE TABLE IF NOT EXISTS mira_migration SCHEMAFULL PERMISSIONS NONE")
            .await?
            .check()?;
        Ok::<_, surrealdb::Error>(())
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "migration ledger setup timed out"))?
    .map_err(|_| io::Error::other("migration ledger setup failed"))?;

    for &(version, sql) in MIGRATIONS {
        db = timeout(Duration::from_secs(30), async {
            let transaction = db.begin().await?;
            let id = RecordId::new("mira_migration", version);
            let applied: Option<Value> = transaction.select(id.clone()).await?;
            if applied.is_some() {
                return transaction.cancel().await;
            }

            transaction.query(sql).await?.check()?;
            transaction
                .query("CREATE ONLY $id")
                .bind(("id", id))
                .await?
                .check()?;
            transaction.commit().await
        })
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                format!("migration {version} timed out"),
            )
        })?
        .map_err(|error| io::Error::other(format!("migration {version} failed: {error}")))?;
    }
    Ok(())
}
