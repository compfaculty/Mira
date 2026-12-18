//! Shared infrastructure for the two database examples. No framework API.
#![forbid(unsafe_code)]
#![cfg(feature = "surrealdb")]

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::post,
};
use serde::Deserialize;
use std::{collections::BTreeMap, io};
use surrealdb::types::RecordId;

pub mod database;
use database::{Db, HttpError, UNAVAILABLE, request};

// Compile the same session implementation that the CLI ships in generated apps.
#[cfg(test)]
#[path = "../../reference-app/src/items.rs"]
mod items;
#[path = "../../reference-app/src/login_limit.rs"]
mod login_limit;
#[path = "../../reference-app/src/sessions.rs"]
mod sessions;
#[cfg(feature = "totp")]
#[path = "../../reference-app/src/totp.rs"]
mod totp;

pub fn protect(server: &mira::Server, app: Router) -> io::Result<Router> {
    Ok(sessions::RequestPolicy::for_server(server)?.protect(app))
}

pub enum Mode {
    Password,
    #[cfg(feature = "totp")]
    TwoFactor,
}
pub fn accounts(server: &mira::Server, db: Db, mode: Mode) -> io::Result<Router> {
    #[cfg(not(feature = "totp"))]
    let Mode::Password = mode;
    let policy = sessions::RequestPolicy::for_server(server)?;
    let routes = sessions::router(
        db.clone(),
        policy.cookies,
        #[cfg(feature = "totp")]
        match mode {
            Mode::Password => None,
            Mode::TwoFactor => Some(totp::EnrollmentKey::from_env()?),
        },
    );
    Ok(routes.merge(
        Router::new()
            .route("/register", post(register))
            .layer(DefaultBodyLimit::max(4096))
            .with_state(db),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    username: String,
    password: String,
}

async fn register(
    State(db): State<Db>,
    Json(input): Json<Registration>,
) -> Result<StatusCode, HttpError> {
    if !(1..=64).contains(&input.username.len())
        || !input
            .username
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
        || !(12..=256).contains(&input.password.len())
    {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid username or password length",
        ));
    }
    let _permit = password_budget(&db, &input.username).await?;
    // The unique username index arbitrates simultaneous registrations.
    const CREATE: &str = "CREATE mira_user SET username=$name,
        password_hash=crypto::argon2::generate($password) RETURN VALUE id";
    let mut result = request(
        db.query(CREATE)
            .bind(("name", input.username.clone()))
            .bind(("password", input.password)),
    )
    .await?;
    if result.take_errors().is_empty() {
        let ids: Vec<RecordId> = result.take(0).map_err(|_| UNAVAILABLE)?;
        if ids.len() == 1 {
            return Ok(StatusCode::CREATED);
        }
    }
    let taken: Vec<RecordId> = request(
        db.query("SELECT VALUE id FROM mira_user WHERE username=$name LIMIT 1")
            .bind(("name", input.username)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?
    .take(0)
    .map_err(|_| UNAVAILABLE)?;
    if !taken.is_empty() {
        return Err((StatusCode::CONFLICT, "username unavailable"));
    }
    Err(UNAVAILABLE)
}

pub async fn profile(
    State(db): State<Db>,
    User(owner): User,
) -> Result<Json<BTreeMap<&'static str, String>>, HttpError> {
    let username: Option<String> = request(
        db.query("SELECT VALUE username FROM ONLY $owner")
            .bind(("owner", owner)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?
    .take(0)
    .map_err(|_| UNAVAILABLE)?;
    Ok(Json(BTreeMap::from([(
        "username",
        username.ok_or(sessions::UNAUTHORIZED)?,
    )])))
}

pub struct User(pub RecordId);
impl axum::extract::FromRequestParts<Db> for User {
    type Rejection = HttpError;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Db,
    ) -> Result<Self, HttpError> {
        sessions::Principal::from_request_parts(parts, state)
            .await
            .map(|p| Self(p.0))
    }
}

#[cfg(feature = "totp")]
pub fn session_digest(request: &axum::extract::Request) -> Result<String, HttpError> {
    let cookies = request
        .extensions()
        .get::<sessions::SessionCookies>()
        .ok_or(UNAVAILABLE)?;
    let digest = cookies
        .digest_from_headers(request.headers())?
        .ok_or(sessions::UNAUTHORIZED)?;
    Ok(digest)
}

#[cfg(feature = "totp")]
pub async fn verify_admin(db: &Db, digest: String) -> Result<RecordId, HttpError> {
    sessions::owner_for_token(db, digest, sessions::SessionAccess::Admin).await
}

/// Bound costly operations on untrusted account input.
pub async fn password_budget(
    db: &Db,
    username: &str,
) -> Result<tokio::sync::SemaphorePermit<'static>, HttpError> {
    const LIMITED: HttpError = (StatusCode::TOO_MANY_REQUESTS, "try again shortly");
    let permit = login_limit::IN_FLIGHT.try_acquire().map_err(|_| LIMITED)?;
    if !login_limit::reserve(db, username).await? {
        return Err(LIMITED);
    }
    Ok(permit)
}
