#![forbid(unsafe_code)]
mod token;
use aws_lc_rs::hmac;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post},
};
use mira_auth_cookbook::{
    Db, HttpError, MISSING, Mode, UNAUTHORIZED, User, bearer, digest, rows, run, secret,
    valid_secret,
};
use mira_example_support::database::{UNAVAILABLE, required_env};
use serde::{Deserialize, Serialize};
use std::{
    io,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};
use zeroize::Zeroizing;

type Key = Arc<hmac::Key>;
fn now() -> Result<u64, HttpError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| UNAVAILABLE)
}

#[derive(Serialize)]
struct Pair {
    access_token: String,
    refresh_token: String,
    family: String,
    expires_in: u64,
}

fn pair(
    key: &Key,
    subject: String,
    family: String,
    refresh: String,
) -> Result<Json<Pair>, HttpError> {
    Ok(Json(Pair {
        access_token: token::issue(key, subject, family.clone(), now()?)?,
        refresh_token: format!("{family}.{refresh}"),
        family,
        expires_in: token::LIFETIME,
    }))
}

fn record(id: &str) -> RecordId {
    RecordId::new("token_family", id.to_owned())
}

async fn issue(
    State(db): State<Db>,
    Extension(key): Extension<Key>,
    User(owner): User,
) -> Result<Json<Pair>, HttpError> {
    let family = secret();
    let refresh = secret();
    let RecordIdKey::String(subject) = owner.key.clone() else {
        return Err(UNAVAILABLE);
    };
    const SQL: &str = "CREATE $family
        SET owner=$owner,current_hash=$hash,expires_at=time::now()+1h
        RETURN VALUE id";
    let created: Vec<RecordId> = rows(
        db.query(SQL)
            .bind(("family", record(&family)))
            .bind(("owner", owner))
            .bind(("hash", digest(&refresh))),
        0,
    )
    .await?;
    if created.len() != 1 {
        return Err(UNAVAILABLE);
    }
    pair(&key, subject, family, refresh)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refresh {
    refresh_token: String,
}

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb::types")]
struct Rotation {
    subject: String,
    revoked: bool,
}

async fn rotate(
    State(db): State<Db>,
    Extension(key): Extension<Key>,
    Json(input): Json<Refresh>,
) -> Result<Json<Pair>, HttpError> {
    let (family, old) = input.refresh_token.split_once('.').ok_or(UNAUTHORIZED)?;
    if !valid_secret(family) || !valid_secret(old) {
        return Err(UNAUTHORIZED);
    }
    let next = secret();
    let mut results: Vec<Rotation> = rows(
        db.query(include_str!("rotate.surql"))
            .bind(("family", record(family)))
            .bind(("old", digest(old)))
            .bind(("new", digest(&next))),
        0,
    )
    .await?;
    let result = results.pop().filter(|r| !r.revoked).ok_or(UNAUTHORIZED)?;
    pair(&key, result.subject, family.into(), next)
}

async fn me(
    State(db): State<Db>,
    Extension(key): Extension<Key>,
    headers: HeaderMap,
) -> Result<Json<String>, HttpError> {
    let claims = token::verify(&key, bearer(&headers)?, now()?)?;
    let names = rows(
        db.query(
            "SELECT VALUE owner.username FROM $family WHERE owner=$owner AND owner.id!=NONE
        AND !revoked AND expires_at>time::now()",
        )
        .bind(("family", record(&claims.sid)))
        .bind(("owner", RecordId::new("mira_user", claims.sub))),
        0,
    )
    .await?;
    names.into_iter().next().map(Json).ok_or(UNAUTHORIZED)
}

async fn revoke(
    State(db): State<Db>,
    User(owner): User,
    Path(family): Path<String>,
) -> Result<StatusCode, HttpError> {
    let ids: Vec<RecordId> = rows(
        db.query("UPDATE $family SET revoked=true WHERE owner=$owner RETURN VALUE id")
            .bind(("family", record(&family)))
            .bind(("owner", owner)),
        0,
    )
    .await?;
    if ids.len() != 1 {
        return Err(MISSING);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    run(
        "mira_jwt",
        Mode::Password,
        &[("0012_tokens", include_str!("schema.surql"))],
        |db, accounts| {
            let encoded = Zeroizing::new(required_env("MIRA_JWT_KEY")?);
            let mut bytes = Zeroizing::new([0u8; 32]);
            hex::decode_to_slice(encoded.as_bytes(), bytes.as_mut()).map_err(|_| {
                io::Error::other("MIRA_JWT_KEY requires 32 random bytes encoded as hex")
            })?;
            let key = Arc::new(hmac::Key::new(hmac::HMAC_SHA256, bytes.as_ref()));
            Ok(Router::new()
                .route("/tokens", post(issue))
                .route("/tokens/{family}", delete(revoke))
                .route("/refresh", post(rotate))
                .route("/me", get(me))
                .layer(Extension(key))
                .with_state(db)
                .merge(accounts))
        },
    )
    .await
}
