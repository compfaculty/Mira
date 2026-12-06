//! The Mira HTTP baseline.

#![forbid(unsafe_code)]

use axum::{Router, routing::get};

mod server;

#[cfg(feature = "admin")]
pub use mira_admin as admin;

pub use server::{Server, VerifiedProxyHttps};

/// Returns a router with a process liveness endpoint at `GET /healthz`.
///
/// This endpoint returns a static response and does not check dependencies.
pub fn router() -> Router {
    Router::new().route("/healthz", get(|| async { "ok" }))
}
