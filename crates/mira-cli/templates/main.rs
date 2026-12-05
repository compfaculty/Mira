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
const DATABASE: &str = env!("CARGO_PKG_NAME");

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    #[cfg(feature = "surrealdb")]
    {
        database::run().await
    }
    #[cfg(not(feature = "surrealdb"))]
    {
        mira::Server::from_env()?
            .serve_with_graceful_shutdown(mira::router())
            .await
    }
}
