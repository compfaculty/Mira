#![forbid(unsafe_code)]

mod account;
mod admin;
mod cart;
mod pages;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, header},
    routing::{get, post},
};
use mira_example_support::{
    accounts,
    database::{self, Db, HttpError, UNAVAILABLE, request},
    protect,
};
use std::{env, io, time::Duration};
use surrealdb::{method::Query, types::SurrealValue};

const NAME: &str = "mira_bookstore";

async fn rows<T: SurrealValue>(
    query: Query<'_, surrealdb::engine::remote::ws::Client>,
) -> Result<Vec<T>, HttpError> {
    request(query)
        .await?
        .check()
        .map_err(|_| UNAVAILABLE)?
        .take(0)
        .map_err(|_| UNAVAILABLE)
}

async fn seed() -> io::Result<()> {
    let password = database::required_env("MIRA_DEMO_PASSWORD")?;
    let staff = database::required_env("MIRA_STAFF_PASSWORD")?;
    if staff == password
        || !(12..=256).contains(&staff.len())
        || !(12..=256).contains(&password.len())
    {
        return Err(io::Error::other(
            "expected distinct 12 to 256 byte demo passwords",
        ));
    }
    let db = database::migration_connection(NAME).await?;
    tokio::time::timeout(
        Duration::from_secs(10),
        db.query(include_str!("seed.surql"))
            .bind(("password", password))
            .bind(("staff", staff))
            .into_future(),
    )
    .await
    .map_err(|_| io::Error::other("seed timed out"))?
    .and_then(|r| r.check())
    .map_err(|_| io::Error::other("seed failed, use a freshly migrated demo database"))?;
    Ok(())
}

fn shop(db: Db) -> Router {
    Router::new()
        .route("/", get(pages::catalog))
        .route("/books/{id}", get(pages::book))
        .route("/cart", get(cart::view).post(cart::edit))
        .route("/checkout", post(cart::checkout))
        .route("/orders", get(cart::history))
        .route("/orders/{id}", get(cart::detail))
        .route("/account", get(pages::account))
        .route(
            "/shop.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("shop.css"),
                )
            }),
        )
        .route_layer(axum::middleware::map_response(sign_in_prompt))
        .with_state(db)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    match env::args_os().nth(1) {
        Some(cmd) if cmd == "migrate" && env::args_os().len() == 2 => {
            return database::migrate(
                NAME,
                &[("0012_shop", include_str!("../migrations/0012_shop.surql"))],
            )
            .await;
        }
        Some(cmd) if cmd == "seed" && env::args_os().len() == 2 => return seed().await,
        Some(_) => return Err(io::Error::other("expected migrate, seed or no arguments")),
        None => {}
    }
    let server = mira::Server::from_env()?;
    let db = database::runtime(NAME).await?;
    let auth = accounts(&server, db.clone(), mira_example_support::Mode::TwoFactor)?;
    let site = shop(db.clone())
        .merge(account::forms(auth.clone()))
        .merge(auth)
        .layer(DefaultBodyLimit::max(4096))
        .merge(admin::router(db.clone())?)
        .route_layer(axum::middleware::map_response(browser_headers));
    let app = mira::router()
        .merge(database::readiness_router(db))
        .merge(protect(&server, site)?);
    server.serve_with_graceful_shutdown(app).await
}

async fn browser_headers(mut response: axum::response::Response) -> axum::response::Response {
    let headers = response.headers_mut();
    const POLICY: &str = "default-src 'none'; style-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Preserve the browser Origin on same-site form posts for RequestPolicy.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    response
}

// Keep the 401 status for clients and give browser visitors a way forward.
async fn sign_in_prompt(response: axum::response::Response) -> axum::response::Response {
    use axum::response::IntoResponse;
    if response.status() != axum::http::StatusCode::UNAUTHORIZED {
        return response;
    }
    let message = r#"<p><a href="/signin">Sign in</a> or <a href="/join">create an account</a> to shop and view orders.</p>"#;
    (
        response.status(),
        pages::page("Sign in to continue", message.into()),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn public_forms_and_admin_fail_closed_without_a_session() {
        let db: Db = std::sync::Arc::new(surrealdb::Surreal::init());
        let server = mira::Server::from_env().unwrap();
        let app = protect(&server, shop(db.clone()).merge(admin::router(db).unwrap())).unwrap();
        for path in [
            "/account",
            "/cart",
            "/orders",
            "/orders/unknown",
            "/admin",
            "/admin/products",
        ] {
            let req = Request::get(path)
                .header("host", "127.0.0.1:3000")
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), 401, "{path}");
            assert_eq!(res.headers()["cache-control"], "no-store");
        }
        let req = Request::post("/cart")
            .header("host", "127.0.0.1:3000")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(req).await.unwrap().status(), 403);
    }

    #[test]
    fn html_form_and_currency_boundaries() {
        assert_eq!(pages::escape("<b>&\"'"), "&lt;b&gt;&amp;&quot;&#39;");
        assert_eq!(pages::money(5), "$0.05");
        assert_eq!(pages::money(12345), "$123.45");
        assert!(account::parse(b"quantity=1&quantity=2").is_err());
    }
}
