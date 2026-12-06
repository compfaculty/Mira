mod store;

use std::{io, sync::Arc, time::Duration};

use aws_lc_rs::hmac;
use axum::{
    Extension, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, FromRequest, OriginalUri, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::any,
};
use mira::admin::{
    ADMIN_MAX_FORM_BYTES, AdminContext, AdminHtml, AdminMethod, AdminPrincipal, AdminRegistry,
    AdminRequest, AdminResponse, AdminService, CsrfProtector,
};
use surrealdb::{Surreal, engine::remote::ws::Client, types::RecordId};

use crate::{
    database::{HttpError, UNAVAILABLE},
    sessions::{self, SessionAccess, SessionCookies, UNAUTHORIZED},
};

const MOUNT: &str = "/admin";

struct AdminState {
    db: Arc<Surreal<Client>>,
    csrf_key: hmac::Key,
    ui: AdminHtml,
    registry: AdminRegistry,
}

#[derive(Clone)]
struct AdminSession {
    owner: RecordId,
    principal: String,
    csrf: String,
    session_digest: String,
}

impl AdminSession {
    fn new(owner: RecordId, session_digest: &str, key: &hmac::Key) -> Self {
        let principal = surrealdb::types::ToSql::to_sql(&owner);
        let mut mac = hmac::Context::with_key(key);
        mac.update(b"mira-admin-csrf-v1:");
        mac.update(session_digest.as_bytes());
        mac.update(principal.as_bytes());
        let csrf = hex::encode(mac.sign());
        Self {
            owner,
            principal,
            csrf,
            session_digest: session_digest.into(),
        }
    }
}

impl CsrfProtector for AdminSession {
    fn token(&self, principal: &AdminPrincipal<'_>) -> Option<&str> {
        (principal.id == self.principal).then_some(self.csrf.as_str())
    }

    fn verify(&self, principal: &AdminPrincipal<'_>, submitted: &str) -> bool {
        self.token(principal).is_some_and(|expected| {
            aws_lc_rs::constant_time::verify_slices_are_equal(
                expected.as_bytes(),
                submitted.as_bytes(),
            )
            .is_ok()
        })
    }
}

pub(super) fn router(db: Arc<Surreal<Client>>) -> io::Result<Router> {
    let ui = AdminHtml::new(MOUNT).map_err(io::Error::other)?;
    let mount = ui.mount().to_owned();
    let mut registry = AdminRegistry::default();
    registry.register(store::ITEMS).map_err(io::Error::other)?;
    let state = Arc::new(AdminState {
        db,
        csrf_key: hmac::Key::generate(hmac::HMAC_SHA256, &aws_lc_rs::rand::SystemRandom::new())
            .map_err(|_| io::Error::other("admin CSRF key generation failed"))?,
        ui,
        registry,
    });
    Ok(Router::new()
        .route(&mount, any(dispatch))
        .route(&format!("{mount}/{{*rest}}"), any(dispatch))
        .layer(DefaultBodyLimit::max(ADMIN_MAX_FORM_BYTES))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_admin))
        .with_state(state))
}

async fn require_admin(
    State(state): State<Arc<AdminState>>,
    Extension(cookies): Extension<SessionCookies>,
    mut request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let token_hash = cookies
        .digest_from_headers(request.headers())?
        .ok_or(UNAUTHORIZED)?;
    let owner =
        sessions::owner_for_token(&state.db, token_hash.clone(), SessionAccess::Admin).await?;
    request
        .extensions_mut()
        .insert(AdminSession::new(owner, &token_hash, &state.csrf_key));
    Ok(next.run(request).await)
}

async fn dispatch(
    State(state): State<Arc<AdminState>>,
    Extension(session): Extension<AdminSession>,
    OriginalUri(uri): OriginalUri,
    request: Request,
) -> Result<Response, HttpError> {
    let (parts, body) = request.into_parts();
    let head = parts.method == Method::HEAD;
    let method = match parts.method {
        Method::GET | Method::HEAD => AdminMethod::Get,
        Method::POST => AdminMethod::Post,
        _ => AdminMethod::Other,
    };
    let content_type = parts.headers.get(header::CONTENT_TYPE).cloned();
    let body = if method == AdminMethod::Post {
        let body = tokio::time::timeout(
            Duration::from_secs(5),
            Bytes::from_request(Request::from_parts(parts, body), &state),
        )
        .await
        .map_err(|_| (StatusCode::REQUEST_TIMEOUT, "admin form read timed out"))?
        .map_err(|error| (error.status(), "admin form could not be read"))?;
        // A session can be revoked while a client uploads its form.
        let owner = sessions::owner_for_token(
            &state.db,
            session.session_digest.clone(),
            SessionAccess::Admin,
        )
        .await?;
        if owner != session.owner {
            return Err(UNAUTHORIZED);
        }
        body
    } else {
        Bytes::new()
    };
    let content_type = content_type.as_ref().and_then(|value| value.to_str().ok());
    let correlation_id = hex::encode(rand::random::<[u8; 16]>());
    let context = AdminContext {
        principal: Some(AdminPrincipal {
            id: &session.principal,
        }),
        correlation_id: &correlation_id,
    };
    let policy = store::OwnerPolicy {
        owner: session.owner.clone(),
        principal: session.principal.clone(),
    };
    let store = store::ItemStore(state.db.clone());
    let service = AdminService::new(&state.registry, &policy, &store);
    let pending = state.ui.dispatch(
        &service,
        &context,
        &session,
        AdminRequest {
            method,
            path: uri.path(),
            query: uri.query().unwrap_or_default(),
            content_type,
            body: &body,
        },
    );
    let result = if method == AdminMethod::Get {
        tokio::time::timeout(Duration::from_secs(2), pending)
            .await
            .map_err(|_| UNAVAILABLE)?
    } else {
        pending.await
    };
    to_response(result, head)
}

fn to_response(response: AdminResponse, head: bool) -> Result<Response, HttpError> {
    let status = StatusCode::from_u16(response.status).map_err(|_| UNAVAILABLE)?;
    let mut mapped = (status, Body::empty()).into_response();
    let headers = mapped.headers_mut();
    for (name, value) in response.headers {
        let name = header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| UNAVAILABLE)?;
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(response.content_type),
    );
    if let Some(location) = response.location {
        headers.insert(
            header::LOCATION,
            HeaderValue::try_from(location).map_err(|_| UNAVAILABLE)?,
        );
    }
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from(response.body.len()),
    );
    if !head {
        *mapped.body_mut() = Body::from(response.body);
    }
    Ok(mapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    fn session(owner: &str, digest: &str) -> AdminSession {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &[17; 32]);
        AdminSession::new(RecordId::new("mira_user", owner), digest, &key)
    }

    #[test]
    fn csrf_is_bound_to_the_verified_principal_and_session() {
        let original = session("alice", &"a".repeat(64));
        let rotated = session("alice", &"b".repeat(64));
        let different_owner = session("bob", &"a".repeat(64));
        let alice = AdminPrincipal {
            id: &original.principal,
        };
        let bob = AdminPrincipal {
            id: &different_owner.principal,
        };
        let token = original.token(&alice).unwrap();
        assert!(original.verify(&alice, token));
        assert!(!original.verify(&bob, token));
        assert!(!rotated.verify(&alice, token));
        assert!(!different_owner.verify(&bob, token));
        assert!(!original.verify(&alice, &"0".repeat(64)));
    }

    #[tokio::test]
    async fn auth_fails_closed_before_dispatch_or_body_buffering() {
        let app = router(Arc::new(Surreal::init()))
            .unwrap()
            .layer(Extension(SessionCookies::Loopback));
        for (cookie, status) in [
            (
                "mira_reference_session=invalid".to_owned(),
                StatusCode::UNAUTHORIZED,
            ),
            (
                format!("mira_reference_session={}", "0".repeat(64)),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
        ] {
            let request = axum::http::Request::post("/admin/items/new")
                .header(header::COOKIE, cookie)
                .body(Body::from(vec![0; ADMIN_MAX_FORM_BYTES + 1]))
                .unwrap();
            assert_eq!(app.clone().oneshot(request).await.unwrap().status(), status);
        }
    }

    #[tokio::test]
    async fn maps_head_and_body_limits_and_keeps_the_original_uri_path() {
        // Inject the identity that a successful guard would attach.
        let mut registry = AdminRegistry::default();
        registry.register(store::ITEMS).unwrap();
        let state = Arc::new(AdminState {
            db: Arc::new(Surreal::init()),
            csrf_key: hmac::Key::new(hmac::HMAC_SHA256, &[17; 32]),
            ui: AdminHtml::new(MOUNT).unwrap(),
            registry,
        });
        let app = Router::new()
            .route("/admin", any(dispatch))
            .route("/admin/{*rest}", any(dispatch))
            .layer(DefaultBodyLimit::max(ADMIN_MAX_FORM_BYTES))
            .layer(Extension(session("alice", &"a".repeat(64))))
            .with_state(state);

        let response = app
            .clone()
            .oneshot(
                axum::http::Request::head("/admin")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        assert_eq!(
            response.headers()[header::CONTENT_SECURITY_POLICY],
            mira::admin::ADMIN_CSP
        );
        assert_ne!(response.headers()[header::CONTENT_LENGTH], "0");
        assert!(
            axum::body::to_bytes(response.into_body(), 1)
                .await
                .unwrap()
                .is_empty()
        );

        for (target, expected) in [
            ("/admin/items/new", StatusCode::OK),
            ("/admin/items/%6Eew", StatusCode::SERVICE_UNAVAILABLE),
            ("/admin/items/%256Eew", StatusCode::BAD_REQUEST),
            ("/admin/mira_user", StatusCode::NOT_FOUND),
        ] {
            let request = axum::http::Request::get(target)
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                expected,
                "{target}"
            );
        }
        let response = app
            .oneshot(
                axum::http::Request::post("/admin/items/new")
                    .body(Body::from(vec![0; ADMIN_MAX_FORM_BYTES + 1]))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}
