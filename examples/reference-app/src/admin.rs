use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use surrealdb::{Surreal, engine::remote::ws::Client};

use crate::{
    database::HttpError,
    sessions::{self, SessionAccess, UNAUTHORIZED},
};

pub(super) fn router(db: Arc<Surreal<Client>>) -> Router {
    Router::new()
        .route("/admin", get(|| async { StatusCode::NO_CONTENT }))
        .route_layer(middleware::from_fn_with_state(db, require_admin))
        .layer(middleware::from_fn(sessions::local_request))
}

async fn require_admin(
    State(db): State<Arc<Surreal<Client>>>,
    request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let token_hash = sessions::cookie_digest(request.headers())?.ok_or(UNAUTHORIZED)?;
    sessions::owner_for_token(&db, token_hash, SessionAccess::Admin).await?;
    Ok(next.run(request).await)
}
