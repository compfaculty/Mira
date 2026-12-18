use std::{env, future::IntoFuture, io, sync::Arc, time::Duration};

use axum::{
    Router,
    extract::State,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use surrealdb::{
    Surreal,
    engine::remote::ws::{Client, Ws},
    opt::auth::{Credentials, Record, Signin},
    types::{RecordId, Value, object},
};
use tokio::time::timeout;

pub type Db = Arc<Surreal<Client>>;
pub type HttpError = (StatusCode, &'static str);
pub const UNAVAILABLE: HttpError = (StatusCode::SERVICE_UNAVAILABLE, "database unavailable");

pub async fn runtime(name: &'static str) -> io::Result<Db> {
    let password = required_env("MIRA_DB_PASSWORD")?;
    let db = connect(
        name,
        Record {
            namespace: name.into(),
            database: name.into(),
            access: "mira_reference_runtime".into(),
            params: object! {password:password},
        },
    )
    .await?;
    Ok(Arc::new(db))
}

pub async fn request<T>(
    operation: impl IntoFuture<Output = surrealdb::Result<T>>,
) -> Result<T, HttpError> {
    timeout(Duration::from_secs(2), operation.into_future())
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)
}

pub fn required_env(name: &str) -> io::Result<String> {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name} must be set to a nonempty UTF-8 value"),
            )
        })
}

async fn connect(name: &str, credentials: impl Credentials<Signin>) -> io::Result<Surreal<Client>> {
    timeout(Duration::from_secs(5), async {
        let db = Surreal::new::<Ws>("127.0.0.1:8800")
            .with_capacity(16)
            .await?;
        db.signin(credentials).await?;
        db.use_ns(name).use_db(name).await?;
        Ok::<_, surrealdb::Error>(db)
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "SurrealDB startup timed out"))?
    .map_err(|_| io::Error::other("SurrealDB connection or authentication failed"))
}

pub fn readiness_router(db: Arc<Surreal<Client>>) -> Router {
    Router::new().route("/readyz", get(ready)).with_state(db)
}

async fn ready(State(db): State<Arc<Surreal<Client>>>) -> impl IntoResponse {
    let probe = timeout(Duration::from_secs(1), async {
        let mut result = db
            .query("SELECT VALUE ready FROM mira_probe:ready")
            .await?
            .check()?;
        result.take::<Vec<bool>>(0)
    })
    .await;

    let (status, body) = match probe {
        Ok(Ok(values)) if values == [true] => (StatusCode::OK, "ready"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "database unavailable"),
    };
    (status, [(header::CACHE_CONTROL, "no-store")], body)
}

const MIGRATIONS: &[(&str, &str)] = &[
    (
        "0001_readiness",
        include_str!("../../reference-app/migrations/0001_readiness.surql"),
    ),
    (
        "0002_items",
        include_str!("../../reference-app/migrations/0002_items.surql"),
    ),
    (
        "0003_sessions",
        include_str!("../../reference-app/migrations/0003_sessions.surql"),
    ),
    (
        "0004_totp_enrollment",
        include_str!("../../reference-app/migrations/0004_totp_enrollment.surql"),
    ),
    (
        "0005_totp_sign_in",
        include_str!("../../reference-app/migrations/0005_totp_sign_in.surql"),
    ),
    (
        "0006_recovery_codes",
        include_str!("../../reference-app/migrations/0006_recovery_codes.surql"),
    ),
    (
        "0007_factor_reset",
        include_str!("../../reference-app/migrations/0007_factor_reset.surql"),
    ),
    (
        "0008_admin_policy",
        include_str!("../../reference-app/migrations/0008_admin_policy.surql"),
    ),
    (
        "0009_login_rate_limit",
        include_str!("../../reference-app/migrations/0009_login_rate_limit.surql"),
    ),
    (
        "0010_admin_audit",
        include_str!("../../reference-app/migrations/0010_admin_audit.surql"),
    ),
    ("0011_registration", include_str!("../registration.surql")),
];

pub async fn migrate(name: &'static str, extra: &[(&str, &str)]) -> io::Result<()> {
    let db = migration_connection(name).await?;
    run_migrations(db, extra).await
}

pub async fn migration_connection(name: &str) -> io::Result<Surreal<Client>> {
    connect(
        name,
        surrealdb::opt::auth::Database {
            namespace: name.into(),
            database: name.into(),
            username: required_env("MIRA_MIGRATION_USER")?,
            password: required_env("MIRA_MIGRATION_PASSWORD")?,
        },
    )
    .await
}

async fn run_migrations(mut db: Surreal<Client>, extra: &[(&str, &str)]) -> io::Result<()> {
    timeout(Duration::from_secs(10), async {
        db.query("DEFINE TABLE IF NOT EXISTS mira_migration SCHEMAFULL PERMISSIONS NONE")
            .await?
            .check()?;
        Ok::<_, surrealdb::Error>(())
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "migration ledger setup timed out"))?
    .map_err(|_| io::Error::other("migration ledger setup failed"))?;

    for &(version, sql) in MIGRATIONS.iter().chain(extra) {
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
#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn readiness_fails_closed_when_database_is_unavailable() {
        let app = mira::router().merge(readiness_router(Arc::new(Surreal::init())));

        for (path, status, body) in [
            (
                "/readyz",
                StatusCode::SERVICE_UNAVAILABLE,
                "database unavailable",
            ),
            ("/healthz", StatusCode::OK, "ok"),
        ] {
            let request = Request::get(path).body(Body::empty()).unwrap();
            let response = app.clone().oneshot(request).await.unwrap();

            assert_eq!(response.status(), status);
            assert_eq!(
                axum::body::to_bytes(response.into_body(), 64)
                    .await
                    .unwrap(),
                body
            );
        }
    }
}
