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
    types::object,
};
use tokio::time::timeout;

use crate::DATABASE;

pub(super) type HttpError = (StatusCode, &'static str);
pub(super) const UNAVAILABLE: HttpError = (StatusCode::SERVICE_UNAVAILABLE, "database unavailable");

pub(super) async fn run() -> io::Result<()> {
    if let Some(command) = env::args_os().nth(1) {
        if command == "migrate" && env::args_os().len() == 2 {
            return crate::migrations::run().await;
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unknown command",
        ));
    }

    let server = mira::Server::from_env()?;
    let policy = crate::sessions::RequestPolicy::for_server(&server)?;
    server
        .serve_with_graceful_shutdown(mira::router().merge(router(policy).await?))
        .await
}

async fn router(policy: crate::sessions::RequestPolicy) -> io::Result<Router> {
    #[cfg(feature = "totp")]
    let enrollment_key = crate::totp::EnrollmentKey::from_env()?;
    let password = required_env("MIRA_REFERENCE_DB_PASSWORD")?;
    let db = connect(Record {
        namespace: DATABASE.into(),
        database: DATABASE.into(),
        access: "mira_reference_runtime".into(),
        params: object! { password: password },
    })
    .await?;

    // Cloning the SDK handle creates a new database session.
    let db = Arc::new(db);
    let readiness = readiness_router(db.clone());
    let app = crate::items::router(db.clone());
    #[cfg(feature = "totp")]
    let app = app.merge(crate::admin::router(db.clone())?);
    let app = app.merge(crate::sessions::router(
        db,
        policy.cookies,
        #[cfg(feature = "totp")]
        Some(enrollment_key),
    ));
    Ok(readiness.merge(policy.protect(app)))
}

pub(super) async fn request<T>(
    operation: impl IntoFuture<Output = surrealdb::Result<T>>,
) -> Result<T, HttpError> {
    timeout(Duration::from_secs(2), operation.into_future())
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)
}

pub(super) fn required_env(name: &str) -> io::Result<String> {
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

pub(super) async fn connect(credentials: impl Credentials<Signin>) -> io::Result<Surreal<Client>> {
    timeout(Duration::from_secs(5), async {
        let db = Surreal::new::<Ws>("127.0.0.1:8000")
            .with_capacity(16)
            .await?;
        db.signin(credentials).await?;
        db.use_ns(DATABASE).use_db(DATABASE).await?;
        Ok::<_, surrealdb::Error>(db)
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "SurrealDB startup timed out"))?
    .map_err(|_| io::Error::other("SurrealDB connection or authentication failed"))
}

fn readiness_router(db: Arc<Surreal<Client>>) -> Router {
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
