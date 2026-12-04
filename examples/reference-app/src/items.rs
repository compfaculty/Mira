use std::{future::IntoFuture, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use surrealdb::{
    Surreal,
    engine::remote::ws::Client,
    types::{RecordId, RecordIdKey, SurrealValue},
};
use tokio::time::timeout;

const TABLE: &str = "mira_item";
type Error = (StatusCode, &'static str);
const UNAVAILABLE: Error = (StatusCode::SERVICE_UNAVAILABLE, "database unavailable");
const NOT_FOUND: Error = (StatusCode::NOT_FOUND, "item not found");

#[derive(Deserialize, SurrealValue)]
#[serde(deny_unknown_fields)]
#[surreal(crate = "surrealdb::types")]
struct ItemInput {
    title: String,
}

impl ItemInput {
    fn validate(self) -> Result<Self, Error> {
        let title = self.title.trim();
        if title.is_empty() || title.chars().count() > 100 {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "title must contain 1 to 100 characters",
            ));
        }
        Ok(Self {
            title: title.to_owned(),
        })
    }
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct StoredItem {
    id: RecordId,
    title: String,
}

#[derive(Serialize)]
struct Item {
    id: String,
    title: String,
}

impl TryFrom<StoredItem> for Item {
    type Error = Error;

    fn try_from(stored: StoredItem) -> Result<Self, Self::Error> {
        let RecordIdKey::String(id) = stored.id.key else {
            return Err(UNAVAILABLE);
        };
        Ok(Self {
            id,
            title: stored.title,
        })
    }
}

pub(super) fn router(db: Arc<Surreal<Client>>) -> Router {
    Router::new()
        .route("/items", post(create))
        .route("/items/{id}", get(read).put(update).delete(remove))
        .layer(DefaultBodyLimit::max(1024))
        .layer(middleware::from_fn(local_host))
        .with_state(db)
}

async fn local_host(request: Request, next: Next) -> Result<Response, Error> {
    if request
        .headers()
        .get(header::HOST)
        .is_some_and(|host| host == "127.0.0.1:3000")
    {
        return Ok(next.run(request).await);
    }
    Err((StatusCode::BAD_REQUEST, "use 127.0.0.1:3000"))
}

fn record_id(id: String) -> Result<RecordId, Error> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err((StatusCode::BAD_REQUEST, "invalid item ID"));
    }
    Ok(RecordId::new(TABLE, id))
}

async fn find_item(
    request: impl IntoFuture<Output = surrealdb::Result<Option<StoredItem>>>,
) -> Result<Option<StoredItem>, Error> {
    timeout(Duration::from_secs(1), request.into_future())
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)
}

async fn create(
    State(db): State<Arc<Surreal<Client>>>,
    Json(input): Json<ItemInput>,
) -> Result<(StatusCode, Json<Item>), Error> {
    let item = find_item(db.create(TABLE).content(input.validate()?))
        .await?
        .ok_or(UNAVAILABLE)?;
    Ok((StatusCode::CREATED, Json(item.try_into()?)))
}

async fn read(
    State(db): State<Arc<Surreal<Client>>>,
    Path(id): Path<String>,
) -> Result<Json<Item>, Error> {
    let item = find_item(db.select(record_id(id)?))
        .await?
        .ok_or(NOT_FOUND)?;
    Ok(Json(item.try_into()?))
}

async fn update(
    State(db): State<Arc<Surreal<Client>>>,
    Path(id): Path<String>,
    Json(input): Json<ItemInput>,
) -> Result<Json<Item>, Error> {
    let item = find_item(db.update(record_id(id)?).content(input.validate()?))
        .await?
        .ok_or(NOT_FOUND)?;
    Ok(Json(item.try_into()?))
}

async fn remove(
    State(db): State<Arc<Surreal<Client>>>,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    find_item(db.delete(record_id(id)?))
        .await?
        .ok_or(NOT_FOUND)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn rejects_invalid_requests_before_database_access() {
        let app = router(Arc::new(Surreal::init()));
        for (method, uri, host, body, status) in [
            (
                "POST",
                "/items",
                "example.test:3000",
                r#"{"title":"valid"}"#,
                StatusCode::BAD_REQUEST,
            ),
            (
                "POST",
                "/items",
                "127.0.0.1:3000",
                r#"{"title":" "}"#,
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                "POST",
                "/items",
                "127.0.0.1:3000",
                r#"{"title":"valid","id":"unexpected"}"#,
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                "GET",
                "/items/invalid%3Aid",
                "127.0.0.1:3000",
                "",
                StatusCode::BAD_REQUEST,
            ),
            (
                "GET",
                "/items/valid-id",
                "127.0.0.1:3000",
                "",
                StatusCode::SERVICE_UNAVAILABLE,
            ),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, host)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status);
        }
    }
}
