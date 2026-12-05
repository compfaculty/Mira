use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::Response,
    routing::post,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use surrealdb::{Surreal, engine::remote::ws::Client, types::RecordId};

use crate::database::{self, HttpError, UNAVAILABLE};

const HOST: &str = "127.0.0.1:3000";
const ORIGIN: &str = "http://127.0.0.1:3000";
const COOKIE: &str = "mira_reference_session";
pub(super) const UNAUTHORIZED: HttpError = (StatusCode::UNAUTHORIZED, "authentication required");
pub(super) type SessionResponse = (StatusCode, [(header::HeaderName, HeaderValue); 1]);

const ISSUE_SESSION: &str = "
BEGIN;
LET $enrollment = SELECT VALUE enrollment_id FROM ONLY $factor WHERE verified_at != NONE;
IF $enrollment != NONE AND !$totp_enabled {
    NONE
} ELSE {
    LET $pending = $enrollment != NONE;
    UPSERT ONLY $session_id SET owner = $owner, token_hash = $token_hash,
        expires_at = time::now() + (IF $pending { 5m } ELSE { 30m }),
        totp_enrollment_id = $enrollment, pending_attempts = IF $pending { 0 } ELSE { NONE };
    $pending
};
COMMIT;";
const ISSUE_DECISION: usize = 2;

#[derive(Clone)]
pub(super) struct LoginState {
    pub(super) db: Arc<Surreal<Client>>,
    next_attempt: Arc<Mutex<Instant>>,
    #[cfg(feature = "totp")]
    pub(super) enrollment_key: Arc<crate::totp::EnrollmentKey>,
}

impl LoginState {
    pub(super) fn limit_password_attempt(&self) -> Result<(), HttpError> {
        let mut next = self.next_attempt.lock().map_err(|_| UNAVAILABLE)?;
        let now = Instant::now();
        if now < *next {
            return Err((StatusCode::TOO_MANY_REQUESTS, "try again shortly"));
        }
        *next = now + Duration::from_secs(1);
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    username: String,
    password: String,
}

pub(super) struct Principal(pub(super) RecordId);

impl FromRequestParts<Arc<Surreal<Client>>> for Principal {
    type Rejection = HttpError;

    async fn from_request_parts(
        parts: &mut Parts,
        db: &Arc<Surreal<Client>>,
    ) -> Result<Self, Self::Rejection> {
        let token_hash = cookie_digest(&parts.headers)?.ok_or(UNAUTHORIZED)?;
        owner_for_token(db, token_hash, SessionAccess::Application)
            .await
            .map(Self)
    }
}

pub(super) enum SessionAccess {
    Application,
    #[cfg(feature = "totp")]
    Admin,
}

pub(super) async fn owner_for_token(
    db: &Surreal<Client>,
    token_hash: String,
    access: SessionAccess,
) -> Result<RecordId, HttpError> {
    let require_admin = match access {
        SessionAccess::Application => false,
        #[cfg(feature = "totp")]
        SessionAccess::Admin => true,
    };
    let mut response = database::request(
        db.query(
            "SELECT VALUE owner FROM mira_session WHERE token_hash = $token_hash
             AND expires_at > time::now() AND owner.id != NONE AND pending_attempts = NONE
             AND totp_enrollment_id = (SELECT VALUE enrollment_id
                 FROM ONLY type::record('mira_totp', record::id($parent.owner))
                 WHERE verified_at != NONE)
             AND (!$require_admin OR (owner.is_admin = true AND totp_enrollment_id != NONE))
             LIMIT 1",
        )
        .bind(("token_hash", token_hash))
        .bind(("require_admin", require_admin)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let owners: Vec<RecordId> = response.take(0).map_err(|_| UNAVAILABLE)?;
    owners.into_iter().next().ok_or(UNAUTHORIZED)
}

pub(super) fn router(
    db: Arc<Surreal<Client>>,
    #[cfg(feature = "totp")] enrollment_key: crate::totp::EnrollmentKey,
) -> Router {
    let app = Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout));
    #[cfg(feature = "totp")]
    let app = app
        .route("/login/totp", post(crate::totp::verify_login))
        .route("/login/recovery", post(crate::totp::recover_login))
        .route("/totp/reset", post(crate::totp::reset))
        .route("/totp/enroll", post(crate::totp::start))
        .route("/totp/enroll/confirm", post(crate::totp::confirm));
    app.layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(local_request))
        .with_state(LoginState {
            db,
            next_attempt: Arc::new(Mutex::new(Instant::now())),
            #[cfg(feature = "totp")]
            enrollment_key: Arc::new(enrollment_key),
        })
}

pub(super) async fn local_request(request: Request, next: Next) -> Result<Response, HttpError> {
    let headers = request.headers();
    if !headers
        .get_all(header::HOST)
        .iter()
        .map(HeaderValue::as_bytes)
        .eq([HOST.as_bytes()])
    {
        return Err((StatusCode::BAD_REQUEST, "use 127.0.0.1:3000"));
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD)
        && !headers
            .get_all(header::ORIGIN)
            .iter()
            .map(HeaderValue::as_bytes)
            .eq([ORIGIN.as_bytes()])
    {
        return Err((StatusCode::FORBIDDEN, "same-origin request required"));
    }
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

async fn login(
    State(state): State<LoginState>,
    Json(input): Json<Credentials>,
) -> Result<SessionResponse, HttpError> {
    if input.username.is_empty()
        || input.username.len() > 64
        || !input.username.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
        || input.password.is_empty()
        || input.password.len() > 256
    {
        return Err(UNAUTHORIZED);
    }
    state.limit_password_attempt()?;

    let mut response = database::request(
        state
            .db
            .query(
                "SELECT VALUE id FROM mira_user WHERE username = $username
             AND crypto::argon2::compare(password_hash, $password) LIMIT 1",
            )
            .bind(("username", input.username))
            .bind(("password", input.password)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let ids: Vec<RecordId> = response.take(0).map_err(|_| UNAVAILABLE)?;
    let owner = ids.into_iter().next().ok_or(UNAUTHORIZED)?;
    let session = RecordId::new("mira_session", owner.key.clone());
    let factor = RecordId::new("mira_totp", owner.key.clone());
    let (token, token_hash) = new_token();
    let mut response = database::request(
        state
            .db
            .query(ISSUE_SESSION)
            .bind(("session_id", session))
            .bind(("factor", factor))
            .bind(("owner", owner))
            .bind(("token_hash", token_hash))
            .bind(("totp_enabled", cfg!(feature = "totp"))),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;

    match response.take(ISSUE_DECISION).map_err(|_| UNAVAILABLE)? {
        Some(true) => session_response(StatusCode::ACCEPTED, &token, 300),
        Some(false) => session_response(StatusCode::NO_CONTENT, &token, 1800),
        None => Err(UNAUTHORIZED),
    }
}

pub(super) fn new_token() -> (String, String) {
    let token = hex::encode(rand::random::<[u8; 32]>());
    let token_hash = digest(&token);
    (token, token_hash)
}

pub(super) fn session_response(
    status: StatusCode,
    token: &str,
    max_age: u16,
) -> Result<SessionResponse, HttpError> {
    let cookie = HeaderValue::from_str(&format!(
        "{COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age}"
    ))
    .map_err(|_| UNAVAILABLE)?;
    Ok((status, [(header::SET_COOKIE, cookie)]))
}

async fn logout(
    State(state): State<LoginState>,
    headers: HeaderMap,
) -> Result<SessionResponse, HttpError> {
    if let Some(token_hash) = cookie_digest(&headers)? {
        database::request(
            state
                .db
                .query("DELETE mira_session WHERE token_hash = $token_hash")
                .bind(("token_hash", token_hash)),
        )
        .await?
        .check()
        .map_err(|_| UNAVAILABLE)?;
    }
    Ok(cleared_session())
}

pub(super) fn cleared_session() -> SessionResponse {
    let cookie = HeaderValue::from_static(
        "mira_reference_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0",
    );
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)])
}

pub(super) fn cookie_digest(headers: &HeaderMap) -> Result<Option<String>, HttpError> {
    let mut token = None;
    for value in headers.get_all(header::COOKIE) {
        for pair in value.to_str().map_err(|_| UNAUTHORIZED)?.split(';') {
            let Some((key, value)) = pair.trim().split_once('=') else {
                continue;
            };
            if key != COOKIE {
                continue;
            }
            if token.is_some()
                || value.len() != 64
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(UNAUTHORIZED);
            }
            token = Some(value);
        }
    }
    Ok(token.map(digest))
}

fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn auth_rejects_ambiguous_cookies_and_fails_closed_on_database_error() {
        let app = crate::items::router(Arc::new(Surreal::init()));
        let token = "f".repeat(64);
        for (cookie, status) in [
            (format!("{COOKIE}=invalid"), StatusCode::UNAUTHORIZED),
            (
                format!("{COOKIE}={token}; {COOKIE}={token}"),
                StatusCode::UNAUTHORIZED,
            ),
            (format!("{COOKIE}={token}"), StatusCode::SERVICE_UNAVAILABLE),
        ] {
            let request = Request::get("/items/test")
                .header(header::HOST, HOST)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            assert_eq!(app.clone().oneshot(request).await.unwrap().status(), status);
        }
    }
}
