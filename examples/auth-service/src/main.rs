#![forbid(unsafe_code)]

use axum::{Router, routing::get};
use mira_example_support::{accounts, database, profile, protect};
use std::{env, io};

const NAME: &str = "mira_auth";

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    match env::args_os().nth(1) {
        Some(cmd) if cmd == "migrate" && env::args_os().len() == 2 => {
            return database::migrate(NAME, &[]).await;
        }
        Some(_) => return Err(io::Error::other("expected migrate or no arguments")),
        None => {}
    }
    let server = mira::Server::from_env()?;
    let db = database::runtime(NAME).await?;
    let routes = accounts(&server, db.clone(), mira_example_support::Mode::Password)?.merge(
        Router::new()
            .route("/me", get(profile))
            .with_state(db.clone()),
    );
    let app = mira::router()
        .merge(database::readiness_router(db))
        .merge(protect(&server, routes)?);
    server.serve_with_graceful_shutdown(app).await
}
