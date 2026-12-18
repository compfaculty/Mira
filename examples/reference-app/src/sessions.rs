use std::{
    io,
    net::Ipv6Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header, request::Parts, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use surrealdb::{Surreal, engine::remote::ws::Client, types::RecordId};
use tokio::sync::SemaphorePermit;

use crate::{
    database::{self, HttpError, UNAVAILABLE},
    login_limit,
};

pub(super) const UNAUTHORIZED: HttpError = (StatusCode::UNAUTHORIZED, "authentication required");
pub(super) type SessionResponse = (StatusCode, [(header::HeaderName, HeaderValue); 1]);

#[derive(Clone)]
pub(super) struct RequestPolicy {
    host: HeaderValue,
    origin: HeaderValue,
    proxied: bool,
    pub(super) cookies: SessionCookies,
}

impl RequestPolicy {
    pub(super) fn loopback() -> Self {
        Self {
            host: HeaderValue::from_static("127.0.0.1:3000"),
            origin: HeaderValue::from_static("http://127.0.0.1:3000"),
            proxied: false,
            cookies: SessionCookies::Loopback,
        }
    }

    pub(super) fn for_server(server: &mira::Server) -> io::Result<Self> {
        if server.is_loopback() {
            return Ok(Self::loopback());
        }
        if let Some(authority) = server.proxy_https_authority() {
            return Self::https(authority.clone(), true);
        }
        let authority = server
            .direct_https_authority()
            .and_then(|authority| authority.parse().ok())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the SurrealDB profile requires loopback HTTP, direct HTTPS with a canonical authority, or proxy HTTPS",
                )
            })?;
        Self::https(authority, false)
    }

    fn https(authority: Authority, proxied: bool) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid HTTPS authentication authority",
            )
        };
        let host = authority.host();
        // Browser Origin serialization normalizes the host and omits the default port.
        let mut origin =
            if let Some(ip) = host.strip_prefix('[').and_then(|ip| ip.strip_suffix(']')) {
                let ip: Ipv6Addr = ip.parse().map_err(|_| invalid())?;
                format!("https://[{ip}]")
            } else {
                format!("https://{}", host.to_ascii_lowercase())
            };
        if let Some(port) = authority.port_u16().filter(|port| *port != 443) {
            origin.push_str(&format!(":{port}"));
        }
        Ok(Self {
            host: HeaderValue::from_str(authority.as_str()).map_err(|_| invalid())?,
            origin: HeaderValue::from_str(&origin).map_err(|_| invalid())?,
            proxied,
            cookies: SessionCookies::Https,
        })
    }

    pub(super) fn protect(self, app: Router) -> Router {
        app.layer(middleware::from_fn_with_state(self, validate_request))
    }
}

// Public test vector generated with SurrealDB 4.0.1's default Argon2 settings.
const MISSING_USER_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$8savyxHQO0zHoZ6joIkc/w$xKIkbwPKAOCcRI0tMlA/g70NH0h+HR78CA1++YaK6aQ";
const VERIFY_PASSWORD: &str = "
LET $user = (SELECT id, password_hash FROM mira_user WHERE username = $username LIMIT 1)[0];
LET $has_hash = type::is_string($user.password_hash);
LET $verified = crypto::argon2::compare(
    IF $has_hash { $user.password_hash } ELSE { $missing_user_hash }, $password
);
RETURN IF $has_hash AND $verified { $user.id } ELSE { NONE };";
const VERIFIED_OWNER: usize = 3;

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
    pub(super) cookies: SessionCookies,
    next_attempt: Arc<Mutex<Instant>>,
    #[cfg(feature = "totp")]
    pub(super) enrollment_key: Option<Arc<crate::totp::EnrollmentKey>>,
}

impl LoginState {
    pub(super) async fn limit_password_attempt(
        &self,
        username: &str,
    ) -> Result<Option<SemaphorePermit<'static>>, PasswordAttemptError> {
        if matches!(self.cookies, SessionCookies::Https) {
            let permit = login_limit::IN_FLIGHT
                .try_acquire()
                .map_err(|_| PasswordAttemptError::Throttled)?;
            if !login_limit::reserve(&self.db, username).await? {
                return Err(PasswordAttemptError::Throttled);
            }
            return Ok(Some(permit));
        }
        let mut next = self.next_attempt.lock().map_err(|_| UNAVAILABLE)?;
        let now = Instant::now();
        if now < *next {
            return Err((StatusCode::TOO_MANY_REQUESTS, "try again shortly").into());
        }
        *next = now + Duration::from_secs(1);
        Ok(None)
    }
}

pub(super) enum PasswordAttemptError {
    Http(HttpError),
    Throttled,
}

impl From<HttpError> for PasswordAttemptError {
    fn from(error: HttpError) -> Self {
        Self::Http(error)
    }
}

impl IntoResponse for PasswordAttemptError {
    fn into_response(self) -> Response {
        match self {
            Self::Http(error) => error.into_response(),
            Self::Throttled => (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, login_limit::RETRY_AFTER)],
                "try again shortly",
            )
                .into_response(),
        }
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
        let cookies = parts
            .extensions
            .get::<SessionCookies>()
            .ok_or(UNAVAILABLE)?;
        let token_hash = cookies
            .digest_from_headers(&parts.headers)?
            .ok_or(UNAUTHORIZED)?;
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
    cookies: SessionCookies,
    #[cfg(feature = "totp")] enrollment_key: Option<crate::totp::EnrollmentKey>,
) -> Router {
    let app = Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout));
    #[cfg(feature = "totp")]
    let app = if enrollment_key.is_some() {
        app.route("/login/totp", post(crate::totp::verify_login))
            .route("/login/recovery", post(crate::totp::recover_login))
            .route("/totp/reset", post(crate::totp::reset))
            .route("/totp/enroll", post(crate::totp::start))
            .route("/totp/enroll/confirm", post(crate::totp::confirm))
    } else {
        app
    };
    app.layer(DefaultBodyLimit::max(4096))
        .with_state(LoginState {
            db,
            cookies,
            next_attempt: Arc::new(Mutex::new(Instant::now())),
            #[cfg(feature = "totp")]
            enrollment_key: enrollment_key.map(Arc::new),
        })
}

async fn validate_request(
    State(policy): State<RequestPolicy>,
    mut request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let valid_target = if policy.proxied {
        request
            .extensions()
            .get::<mira::VerifiedProxyHttps>()
            .is_some()
    } else {
        request.uri().scheme().is_none() && request.uri().authority().is_none()
    };
    let mut response = if !valid_target || !headers.get_all(header::HOST).iter().eq([&policy.host])
    {
        (StatusCode::BAD_REQUEST, "invalid request authority").into_response()
    } else if !matches!(*request.method(), Method::GET | Method::HEAD)
        && !headers.get_all(header::ORIGIN).iter().eq([&policy.origin])
    {
        (StatusCode::FORBIDDEN, "same-origin request required").into_response()
    } else {
        request.extensions_mut().insert(policy.cookies);
        next.run(request).await
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn login(
    State(state): State<LoginState>,
    Json(input): Json<Credentials>,
) -> Result<SessionResponse, PasswordAttemptError> {
    if input.username.is_empty()
        || input.username.len() > 64
        || !input.username.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
        || input.password.is_empty()
        || input.password.len() > 256
    {
        return Err(UNAUTHORIZED.into());
    }
    #[cfg(feature = "totp")]
    let totp_enabled = state.enrollment_key.is_some();
    #[cfg(not(feature = "totp"))]
    let totp_enabled = false;
    let _permit = state.limit_password_attempt(&input.username).await?;

    let mut response = database::request(
        state
            .db
            .query(VERIFY_PASSWORD)
            .bind(("username", input.username))
            .bind(("password", input.password))
            .bind(("missing_user_hash", MISSING_USER_HASH)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;
    let owner = response
        .take::<Option<RecordId>>(VERIFIED_OWNER)
        .map_err(|_| UNAVAILABLE)?
        .ok_or(UNAUTHORIZED)?;
    let session = RecordId::new("mira_session", owner.key.clone());
    let factor = RecordId::new("mira_totp", owner.key.clone());
    let (token, token_hash) = state.cookies.new_token();
    let mut response = database::request(
        state
            .db
            .query(ISSUE_SESSION)
            .bind(("session_id", session))
            .bind(("factor", factor))
            .bind(("owner", owner))
            .bind(("token_hash", token_hash))
            .bind(("totp_enabled", totp_enabled)),
    )
    .await?
    .check()
    .map_err(|_| UNAVAILABLE)?;

    let issued = match response.take(ISSUE_DECISION).map_err(|_| UNAVAILABLE)? {
        Some(true) => state.cookies.issue(StatusCode::ACCEPTED, &token, 300),
        Some(false) => state.cookies.issue(StatusCode::NO_CONTENT, &token, 1800),
        None => Err(UNAUTHORIZED),
    };
    Ok(issued?)
}

async fn logout(
    State(state): State<LoginState>,
    headers: HeaderMap,
) -> Result<SessionResponse, HttpError> {
    if let Some(token_hash) = state.cookies.digest_from_headers(&headers)? {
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
    state.cookies.clear()
}

#[derive(Clone, Copy)]
pub(super) enum SessionCookies {
    Loopback,
    Https,
}

impl SessionCookies {
    fn name(self) -> &'static str {
        match self {
            Self::Loopback => "mira_reference_session",
            Self::Https => "__Host-mira_session",
        }
    }

    pub(super) fn new_token(self) -> (String, String) {
        let token = hex::encode(rand::random::<[u8; 32]>());
        let token_hash = self.digest(&token);
        (token, token_hash)
    }

    pub(super) fn issue(
        self,
        status: StatusCode,
        token: &str,
        max_age: u16,
    ) -> Result<SessionResponse, HttpError> {
        let name = self.name();
        let secure = if matches!(self, Self::Https) {
            "; Secure"
        } else {
            ""
        };
        let cookie = HeaderValue::from_str(&format!(
            "{name}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age}{secure}"
        ))
        .map_err(|_| UNAVAILABLE)?;
        Ok((status, [(header::SET_COOKIE, cookie)]))
    }

    pub(super) fn clear(self) -> Result<SessionResponse, HttpError> {
        self.issue(StatusCode::NO_CONTENT, "", 0)
    }

    pub(super) fn digest_from_headers(
        self,
        headers: &HeaderMap,
    ) -> Result<Option<String>, HttpError> {
        let mut token = None;
        for value in headers.get_all(header::COOKIE) {
            for pair in value.to_str().map_err(|_| UNAUTHORIZED)?.split(';') {
                let Some((key, value)) = pair.trim().split_once('=') else {
                    continue;
                };
                if key != self.name() {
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
        Ok(token.map(|token| self.digest(token)))
    }

    fn digest(self, token: &str) -> String {
        let mut hash = Sha256::new();
        if matches!(self, Self::Https) {
            // Keep tokens issued by the development listener out of HTTPS sessions.
            hash.update(b"mira-https-session-v1:");
        }
        hash.update(token.as_bytes());
        hex::encode(hash.finalize())
    }
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;

    #[test]
    fn https_throttle_response_has_retry_after_and_no_cookie() {
        let response = PasswordAttemptError::Throttled.into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "12");
        assert!(!response.headers().contains_key(header::SET_COOKIE));
    }

    #[tokio::test]
    async fn proxy_policy_requires_verified_transport_metadata() {
        let policy = RequestPolicy::https("APP.example:443".parse().unwrap(), true).unwrap();
        assert_eq!(policy.origin, "https://app.example");
        let app = policy.protect(Router::new().route(
            "/admin",
            axum::routing::get(|| async { StatusCode::NO_CONTENT }),
        ));
        let request = Request::get("https://APP.example:443/admin")
            .header(header::HOST, "APP.example:443")
            .header("x-forwarded-proto", "https")
            .header("x-forwarded-host", "APP.example:443")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn renaming_a_cookie_cannot_reuse_its_session_across_transports() {
        let token = "a".repeat(64);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{}={token}", SessionCookies::Loopback.name())).unwrap(),
        );
        let legacy_digest = SessionCookies::Loopback
            .digest_from_headers(&headers)
            .unwrap();
        assert_eq!(
            legacy_digest,
            Some(hex::encode(Sha256::digest(token.as_bytes())))
        );
        assert_eq!(
            SessionCookies::Https.digest_from_headers(&headers),
            Ok(None)
        );

        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!("{}={token}", SessionCookies::Https.name())).unwrap(),
        );
        let https_digest = SessionCookies::Https.digest_from_headers(&headers).unwrap();
        assert!(https_digest.is_some());
        assert_ne!(https_digest, legacy_digest);
        assert_eq!(
            SessionCookies::Loopback.digest_from_headers(&headers),
            Ok(None)
        );
    }

    #[tokio::test]
    async fn auth_rejects_ambiguous_cookies_and_fails_closed_on_database_error() {
        let app =
            RequestPolicy::loopback().protect(crate::items::router(Arc::new(Surreal::init())));
        let cookie = SessionCookies::Loopback.name();
        let token = "f".repeat(64);
        for (cookie, status) in [
            (format!("{cookie}=invalid"), StatusCode::UNAUTHORIZED),
            (
                format!("{cookie}={token}; {cookie}={token}"),
                StatusCode::UNAUTHORIZED,
            ),
            (format!("{cookie}={token}"), StatusCode::SERVICE_UNAVAILABLE),
        ] {
            let request = Request::get("/items/test")
                .header(header::HOST, "127.0.0.1:3000")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            assert_eq!(app.clone().oneshot(request).await.unwrap().status(), status);
        }
    }
}
