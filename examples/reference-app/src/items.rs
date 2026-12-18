use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Extension, Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use surrealdb::{
    Surreal,
    engine::remote::ws::Client,
    method::Query,
    types::{RecordId, RecordIdKey, SurrealValue},
};

use crate::{
    database::{self, HttpError, UNAVAILABLE},
    sessions::{Principal, SessionAccess, SessionCookies, owner_for_token},
};

const TABLE: &str = "mira_item";
const NOT_FOUND: HttpError = (StatusCode::NOT_FOUND, "item not found");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemInput {
    title: String,
}

impl ItemInput {
    fn validate(self) -> Result<Self, HttpError> {
        Ok(Self {
            title: normalize_title(&self.title)?.to_owned(),
        })
    }
}

pub(super) fn normalize_title(title: &str) -> Result<&str, HttpError> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "title must contain 1 to 100 characters",
        ));
    }
    Ok(title)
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
    type Error = HttpError;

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
        .with_state(db)
}

fn record_id(id: String) -> Result<RecordId, HttpError> {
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

async fn find_item(query: Query<'_, Client>) -> Result<Option<StoredItem>, HttpError> {
    let mut response = database::request(query)
        .await?
        .check()
        .map_err(|_| UNAVAILABLE)?;
    let items: Vec<StoredItem> = response.take(0).map_err(|_| UNAVAILABLE)?;
    Ok(items.into_iter().next())
}

async fn create(
    State(db): State<Arc<Surreal<Client>>>,
    Extension(cookies): Extension<SessionCookies>,
    headers: HeaderMap,
    Json(input): Json<ItemInput>,
) -> Result<(StatusCode, Json<Item>), HttpError> {
    let token_hash = cookies
        .digest_from_headers(&headers)?
        .ok_or(crate::sessions::UNAUTHORIZED)?;
    let owner = owner_for_token(&db, token_hash, SessionAccess::Application).await?;
    let item = find_item(
        db.query("CREATE mira_item SET title = $title, owner = $owner")
            .bind(("title", input.validate()?.title))
            .bind(("owner", owner)),
    )
    .await?
    .ok_or(UNAVAILABLE)?;
    Ok((StatusCode::CREATED, Json(item.try_into()?)))
}

async fn read(
    State(db): State<Arc<Surreal<Client>>>,
    Principal(owner): Principal,
    Path(id): Path<String>,
) -> Result<Json<Item>, HttpError> {
    let item = find_item(
        db.query("SELECT id, title FROM $item WHERE owner = $owner")
            .bind(("item", record_id(id)?))
            .bind(("owner", owner)),
    )
    .await?
    .ok_or(NOT_FOUND)?;
    Ok(Json(item.try_into()?))
}

async fn update(
    State(db): State<Arc<Surreal<Client>>>,
    Extension(cookies): Extension<SessionCookies>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<ItemInput>,
) -> Result<Json<Item>, HttpError> {
    let token_hash = cookies
        .digest_from_headers(&headers)?
        .ok_or(crate::sessions::UNAUTHORIZED)?;
    let owner = owner_for_token(&db, token_hash, SessionAccess::Application).await?;
    let item = find_item(
        db.query("UPDATE $item SET title = $title WHERE owner = $owner")
            .bind(("item", record_id(id)?))
            .bind(("title", input.validate()?.title))
            .bind(("owner", owner)),
    )
    .await?
    .ok_or(NOT_FOUND)?;
    Ok(Json(item.try_into()?))
}

async fn remove(
    State(db): State<Arc<Surreal<Client>>>,
    Extension(cookies): Extension<SessionCookies>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Result<StatusCode, HttpError> {
    drop(body);
    let token_hash = cookies
        .digest_from_headers(&headers)?
        .ok_or(crate::sessions::UNAUTHORIZED)?;
    let owner = owner_for_token(&db, token_hash, SessionAccess::Application).await?;
    find_item(
        db.query("DELETE $item WHERE owner = $owner RETURN BEFORE")
            .bind(("item", record_id(id)?))
            .bind(("owner", owner)),
    )
    .await?
    .ok_or(NOT_FOUND)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{Request, header},
    };
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn requires_local_origin_and_authentication() {
        let app =
            crate::sessions::RequestPolicy::loopback().protect(router(Arc::new(Surreal::init())));
        for (method, uri, host, origin, status) in [
            (
                "POST",
                "/items",
                "example.test:3000",
                "http://127.0.0.1:3000",
                StatusCode::BAD_REQUEST,
            ),
            (
                "POST",
                "/items",
                "127.0.0.1:3000",
                "http://example.test",
                StatusCode::FORBIDDEN,
            ),
            (
                "POST",
                "/items",
                "127.0.0.1:3000",
                "http://127.0.0.1:3000",
                StatusCode::UNAUTHORIZED,
            ),
            (
                "GET",
                "/items/valid-id",
                "127.0.0.1:3000",
                "",
                StatusCode::UNAUTHORIZED,
            ),
            (
                "PUT",
                "/items/valid-id",
                "127.0.0.1:3000",
                "http://127.0.0.1:3000",
                StatusCode::UNAUTHORIZED,
            ),
            (
                "DELETE",
                "/items/valid-id",
                "127.0.0.1:3000",
                "http://127.0.0.1:3000",
                StatusCode::UNAUTHORIZED,
            ),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, host)
                .header(header::ORIGIN, origin)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"title":"valid"}"#))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status);
        }
    }
}
