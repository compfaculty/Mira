#![forbid(unsafe_code)]

use std::io;

#[cfg(feature = "totp")]
mod admin;
#[cfg(feature = "surrealdb")]
mod database;
#[cfg(feature = "surrealdb")]
mod items;
#[cfg(feature = "surrealdb")]
mod login_limit;
#[cfg(feature = "surrealdb")]
mod migrations;
#[cfg(feature = "surrealdb")]
mod sessions;
#[cfg(feature = "totp")]
mod totp;

#[cfg(feature = "surrealdb")]
const DATABASE: &str = "mira_reference";

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    #[cfg(feature = "surrealdb")]
    {
        database::run().await
    }
    #[cfg(not(feature = "surrealdb"))]
    {
        if let Some(command) = std::env::args_os().nth(1) {
            let message = if command == "migrate" {
                "migrations require a database profile. Run cargo run --locked -p mira-reference-app --features surrealdb -- migrate"
            } else {
                "unknown command"
            };
            return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
        }
        mira::Server::from_env()?
            .serve_with_graceful_shutdown(mira::router())
            .await
    }
}
