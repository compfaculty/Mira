//! Translate ordinary browser forms into the shared JSON session routes.
use crate::{
    HttpError, UNAVAILABLE,
    pages::{escape, page},
};
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use std::collections::BTreeMap;
use tower::ServiceExt;

pub const INVALID: HttpError = (StatusCode::BAD_REQUEST, "invalid form");
pub type Fields = BTreeMap<String, String>;
pub fn parse(data: &[u8]) -> Result<Fields, HttpError> {
    let mut fields = Fields::new();
    for (k, v) in form_urlencoded::parse(data) {
        if fields.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(INVALID);
        }
    }
    Ok(fields)
}
pub fn form(headers: &HeaderMap, bytes: &[u8]) -> Result<Fields, HttpError> {
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/x-www-form-urlencoded")
    {
        return Err(INVALID);
    }
    parse(bytes)
}
pub fn forms(auth: Router) -> Router {
    Router::new()
        .route(
            "/signin",
            get(|| async { page("Sign in", credentials("login", "Sign in")) }),
        )
        .route(
            "/join",
            get(|| async { page("Create account", credentials("register", "Register")) }),
        )
        .route("/session/{action}", post(submit))
        .with_state(auth)
}

fn credentials(action: &str, label: &str) -> String {
    format!(
        r#"<form class="panel" method="post" action="/session/{action}">
    <label>Username<input required name="username" pattern="[a-z0-9_\-]{{1,64}}" autocomplete="username"></label>
    <label>Password<input required type="password" minlength="12" name="password"></label>
    <p>Use lowercase letters, digits, underscores or hyphens for your username and at least 12 characters for your password.</p>
    <button>{label}</button> <a href="/join">Create account</a> · <a href="/signin">Sign in</a></form>"#
    )
}

async fn submit(
    State(auth): State<Router>,
    Path(action): Path<String>,
    req: Request,
) -> Result<Response, HttpError> {
    let endpoint = match action.as_str() {
        "login" => "/login",
        "logout" => "/logout",
        "register" => "/register",
        "verify" => "/login/totp",
        "enroll" => "/totp/enroll",
        "confirm" => "/totp/enroll/confirm",
        _ => return Err(INVALID),
    };
    let (parts, body) = req.into_parts();
    let mut req = Request::from_parts(parts, Body::empty());
    let bytes = tokio::time::timeout(std::time::Duration::from_secs(5), to_bytes(body, 4096))
        .await
        .map_err(|_| (StatusCode::REQUEST_TIMEOUT, "form read timed out"))?
        .map_err(|_| INVALID)?;
    let fields = form(req.headers(), &bytes)?;
    *req.uri_mut() = endpoint.parse().map_err(|_| INVALID)?;
    req.headers_mut().remove(header::CONTENT_LENGTH);
    req.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    *req.body_mut() = Body::from(serde_json::to_vec(&fields).map_err(|_| INVALID)?);
    let result = auth.oneshot(req).await.map_err(|_| UNAVAILABLE)?;
    let status = result.status();
    if !status.is_success() {
        let message = format!(
            r#"<p>Check your details or try again later ({status}).</p>
            <a href="/signin">Sign in</a>"#
        );
        let mut response = page("Account request failed", message).into_response();
        *response.status_mut() = status;
        return Ok(response);
    }
    let cookie = result.headers().get(header::SET_COOKIE).cloned();
    let mut response = match action.as_str() {
        "register" => Redirect::to("/signin").into_response(),
        "logout" => Redirect::to("/").into_response(),
        "login" if status == StatusCode::ACCEPTED => {
            let form = r#"<form method="post" action="/session/verify">
            <label>Authenticator code<input name="code" required autocomplete="one-time-code"></label>
            <button>Verify</button></form>"#;
            page("Two-factor sign-in", form.into()).into_response()
        }
        "enroll" | "confirm" => enrollment(&action, result).await?,
        _ => Redirect::to("/account").into_response(),
    };
    if let Some(cookie) = cookie {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

async fn enrollment(action: &str, result: Response) -> Result<Response, HttpError> {
    let data = to_bytes(result.into_body(), 512 * 1024)
        .await
        .map_err(|_| UNAVAILABLE)?;
    let payload: serde_json::Value = serde_json::from_slice(&data).map_err(|_| UNAVAILABLE)?;
    if action == "enroll" {
        let key = escape(payload["setup_key"].as_str().ok_or(UNAVAILABLE)?);
        let id = escape(payload["enrollment_id"].as_str().ok_or(UNAVAILABLE)?);
        let form = format!(
            r#"<p>Enter this setup key in your authenticator app: <code>{key}</code></p>
            <form method="post" action="/session/confirm">
            <input type="hidden" name="enrollment_id" value="{id}">
            <label>Authenticator code<input name="code" required></label><button>Confirm</button></form>"#
        );
        Ok(page("Enable two-factor sign-in", form).into_response())
    } else {
        let codes = payload["recovery_codes"]
            .as_array()
            .ok_or(UNAVAILABLE)?
            .iter()
            .map(|c| c.as_str().map(escape).ok_or(UNAVAILABLE))
            .collect::<Result<Vec<_>, _>>()?
            .join("<br>");
        let html = format!(
            r#"<p>Store these once-only codes securely.</p><code>{codes}</code>
            <p><a href="/signin">Sign in again with a fresh code</a></p>"#
        );
        Ok(page("Save your recovery codes", html).into_response())
    }
}
