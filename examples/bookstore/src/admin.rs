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

use mira_example_support::{
    admin_digest,
    database::{HttpError, UNAVAILABLE},
    verify_admin,
};
const UNAUTHORIZED: HttpError = (StatusCode::UNAUTHORIZED, "authentication required");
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
    for descriptor in store::MODELS {
        registry.register(*descriptor).map_err(io::Error::other)?;
    }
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

    mut request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let token_hash = admin_digest(&request)?;
    let owner = verify_admin(&state.db, token_hash.clone()).await?;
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
        let owner = verify_admin(&state.db, session.session_digest.clone()).await?;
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
    let policy = store::StaffPolicy {
        owner: session.owner.clone(),
        principal: session.principal.clone(),
    };
    let store = store::ShopStore(state.db.clone());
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
