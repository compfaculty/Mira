//! Common startup and small request boundaries for the five runnable recipes.
#![forbid(unsafe_code)]
#![cfg(feature = "surrealdb")]

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderMap, StatusCode, header},
};
pub use mira_example_support::{
    Mode, User,
    database::{Db, HttpError},
};
use mira_example_support::{
    accounts,
    database::{self, UNAVAILABLE, request},
    protect,
};
use sha2::{Digest, Sha256};
use std::{env, io, time::Duration};
use surrealdb::{
    engine::remote::ws::Client,
    method::Query,
    types::{QueryError, SurrealValue},
};

pub const INVALID: HttpError = (StatusCode::BAD_REQUEST, "invalid input");
pub const DENIED: HttpError = (StatusCode::FORBIDDEN, "permission denied");
pub const UNAUTHORIZED: HttpError = (StatusCode::UNAUTHORIZED, "authentication required");
pub const MISSING: HttpError = (StatusCode::NOT_FOUND, "not found");

pub async fn run(
    name: &'static str,
    mode: Mode,
    migrations: &[(&str, &str)],
    routes: impl FnOnce(Db, Router) -> io::Result<Router>,
) -> io::Result<()> {
    match env::args_os().nth(1) {
        Some(cmd) if cmd == "migrate" && env::args_os().len() == 2 => {
            return database::migrate(name, migrations).await;
        }
        Some(_) => return Err(io::Error::other("expected migrate or no arguments")),
        None => {}
    }
    let server = mira::Server::from_env()?;
    if !server.is_loopback() {
        return Err(io::Error::other("cookbook examples require loopback"));
    }
    let db = database::runtime(name).await?;
    let app = routes(db.clone(), accounts(&server, db.clone(), mode)?)?
        .layer(DefaultBodyLimit::max(4096))
        .layer(axum::middleware::from_fn(bounded_request));
    let app = mira::router()
        .merge(database::readiness_router(db))
        .merge(protect(&server, app)?);
    server.serve_with_graceful_shutdown(app).await
}

// Finish reading the body before any cookie-based authorization checks.
async fn bounded_request(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<axum::response::Response, HttpError> {
    let (parts, body) = req.into_parts();
    let data = tokio::time::timeout(Duration::from_secs(5), axum::body::to_bytes(body, 4096))
        .await
        .map_err(|_| (StatusCode::REQUEST_TIMEOUT, "request timed out"))?
        .map_err(|_| (StatusCode::PAYLOAD_TOO_LARGE, "invalid body"))?;
    Ok(next
        .run(axum::extract::Request::from_parts(parts, data.into()))
        .await)
}

pub async fn rows<T: SurrealValue>(
    query: Query<'_, Client>,
    index: usize,
) -> Result<Vec<T>, HttpError> {
    let mut response = request(query).await?;
    let errors = response.take_errors();
    if errors
        .values()
        .any(|e| e.query_details() == Some(&QueryError::TransactionConflict))
    {
        return Err((StatusCode::CONFLICT, "concurrent update"));
    }
    if !errors.is_empty() {
        return Err(UNAVAILABLE);
    }
    response.take(index).map_err(|_| UNAVAILABLE)
}

pub fn secret() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}
pub fn digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}
pub fn valid_secret(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}
pub fn bearer(headers: &HeaderMap) -> Result<&str, HttpError> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let value = values
        .next()
        .and_then(|v| v.to_str().ok())
        .ok_or(UNAUTHORIZED)?;
    let (scheme, token) = value.split_once(' ').ok_or(UNAUTHORIZED)?;
    if values.next().is_some()
        || !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || token.len() > 2048
    {
        return Err(UNAUTHORIZED);
    }
    Ok(token)
}
