//! Cookie sessions manage keys. Only a bearer key can operate its counter.
#![forbid(unsafe_code)]
use axum::{
    Json, Router,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post},
};
use mira_auth_cookbook::{
    DENIED, Db, HttpError, MISSING, Mode, UNAUTHORIZED, User, bearer, digest, rows, run, secret,
    valid_secret,
};
use serde::{Deserialize, Serialize};
use surrealdb::types::{RecordId, SurrealValue};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    Read,
    ReadWrite,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    scope: Scope,
}

#[derive(Serialize)]
struct Issued {
    id: String,
    key: String,
}

#[derive(Serialize, SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Metadata {
    key_id: String,
    writable: bool,
    expires_at: String,
}

async fn create(
    State(db): State<Db>,
    User(owner): User,
    Json(input): Json<Create>,
) -> Result<(StatusCode, Json<Issued>), HttpError> {
    let key = format!("mk_{}", secret());
    let ids: Vec<String> = rows(
        db.query(
            "CREATE api_key SET owner=$owner,digest=$hash,writable=$write,
        expires_at=time::now()+1d RETURN VALUE record::id(id)",
        )
        .bind(("owner", owner))
        .bind(("hash", digest(&key)))
        .bind(("write", matches!(input.scope, Scope::ReadWrite))),
        0,
    )
    .await?;
    let id = ids
        .into_iter()
        .next()
        .ok_or(mira_example_support::database::UNAVAILABLE)?;
    Ok((StatusCode::CREATED, Json(Issued { id, key })))
}

async fn list(
    State(db): State<Db>,
    User(owner): User,
    RawQuery(raw): RawQuery,
) -> Result<Json<Vec<Metadata>>, HttpError> {
    let after = match raw.as_deref() {
        None => String::new(),
        Some(q) => q
            .strip_prefix("after=")
            .filter(|v| {
                !v.is_empty() && v.len() <= 64 && v.bytes().all(|c| c.is_ascii_alphanumeric())
            })
            .ok_or(mira_auth_cookbook::INVALID)?
            .to_owned(),
    };
    rows(
        db.query(
            "SELECT record::id(id) AS key_id,writable,<string>expires_at AS expires_at
        FROM api_key WHERE owner=$owner AND record::id(id)>$after ORDER BY key_id LIMIT 50",
        )
        .bind(("after", after))
        .bind(("owner", owner)),
        0,
    )
    .await
    .map(Json)
}

async fn rotate(
    State(db): State<Db>,
    User(owner): User,
    Path(id): Path<String>,
) -> Result<Json<Issued>, HttpError> {
    let key = format!("mk_{}", secret());
    let ids: Vec<RecordId> = rows(
        db.query(
            "UPDATE $key SET digest=$hash,expires_at=time::now()+1d
        WHERE owner=$owner AND expires_at>time::now() RETURN VALUE id",
        )
        .bind(("key", RecordId::new("api_key", id.clone())))
        .bind(("hash", digest(&key)))
        .bind(("owner", owner)),
        0,
    )
    .await?;
    if ids.len() != 1 {
        return Err(MISSING);
    }
    Ok(Json(Issued { id, key }))
}

async fn revoke(
    State(db): State<Db>,
    User(owner): User,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    let ids: Vec<surrealdb::types::Value> = rows(
        db.query("DELETE $key WHERE owner=$owner RETURN BEFORE")
            .bind(("key", RecordId::new("api_key", id)))
            .bind(("owner", owner)),
        0,
    )
    .await?;
    if ids.len() != 1 {
        return Err(MISSING);
    }
    Ok(StatusCode::NO_CONTENT)
}

fn hash(headers: &HeaderMap) -> Result<String, HttpError> {
    let key = bearer(headers)?;
    if !key.strip_prefix("mk_").is_some_and(valid_secret) {
        return Err(UNAUTHORIZED);
    }
    Ok(digest(key))
}

async fn read(State(db): State<Db>, headers: HeaderMap) -> Result<Json<i64>, HttpError> {
    const SQL: &str = "SELECT VALUE counter FROM api_key
        WHERE digest=$hash AND expires_at>time::now() AND owner.id!=NONE LIMIT 1";
    let counters = rows(db.query(SQL).bind(("hash", hash(&headers)?)), 0).await?;
    counters.into_iter().next().map(Json).ok_or(UNAUTHORIZED)
}

async fn increment(State(db): State<Db>, headers: HeaderMap) -> Result<Json<i64>, HttpError> {
    // Match authorization and apply the change in one statement.
    let counters = rows(
        db.query(
            "UPDATE api_key SET counter+=1 WHERE digest=$hash AND expires_at>time::now()
        AND writable AND owner.id!=NONE RETURN VALUE counter",
        )
        .bind(("hash", hash(&headers)?)),
        0,
    )
    .await?;
    if let Some(value) = counters.into_iter().next() {
        return Ok(Json(value));
    }
    let _ = read(State(db), headers).await?;
    Err(DENIED)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    run(
        "mira_api_keys",
        Mode::Password,
        &[("0012_keys", include_str!("schema.surql"))],
        |db, accounts| {
            Ok(Router::new()
                .route("/keys", get(list).post(create))
                .route("/keys/{id}/rotate", post(rotate))
                .route("/keys/{id}", delete(revoke))
                .route("/counter", get(read).post(increment))
                .with_state(db)
                .merge(accounts))
        },
    )
    .await
}
