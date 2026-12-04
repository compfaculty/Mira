use std::{env, io, sync::Arc, time::Duration};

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
    opt::auth::Database,
};
use tokio::time::timeout;

const DATABASE: &str = "mira_reference";

pub(super) async fn router() -> io::Result<Router> {
    let password = env::var("MIRA_REFERENCE_DB_PASSWORD")
        .ok()
        .filter(|password| !password.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "MIRA_REFERENCE_DB_PASSWORD must be set to a nonempty UTF-8 value",
            )
        })?;

    let db = timeout(Duration::from_secs(5), async {
        let db = Surreal::new::<Ws>("127.0.0.1:8000")
            .with_capacity(16)
            .await?;
        db.signin(Database {
            namespace: DATABASE.into(),
            database: DATABASE.into(),
            username: "mira_reader".into(),
            password,
        })
        .await?;
        db.use_ns(DATABASE).use_db(DATABASE).await?;
        Ok::<_, surrealdb::Error>(db)
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "SurrealDB startup timed out"))?
    .map_err(|_| io::Error::other("SurrealDB connection or authentication failed"))?;

    Ok(readiness_router(db))
}

fn readiness_router(db: Surreal<Client>) -> Router {
    // Cloning the SDK handle creates a new database session.
    Router::new()
        .route("/readyz", get(ready))
        .with_state(Arc::new(db))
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
        let app = mira::router().merge(readiness_router(Surreal::init()));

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
