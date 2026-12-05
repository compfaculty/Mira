#![forbid(unsafe_code)]

use std::io;

#[cfg(feature = "totp")]
mod admin;
#[cfg(feature = "surrealdb")]
mod database;
#[cfg(feature = "surrealdb")]
mod items;
#[cfg(feature = "surrealdb")]
mod migrations;
#[cfg(feature = "surrealdb")]
mod sessions;
#[cfg(feature = "totp")]
mod totp;

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    #[cfg(feature = "surrealdb")]
    if let Some(command) = std::env::args_os().nth(1) {
        if command == "migrate" && std::env::args_os().len() == 2 {
            return migrations::run().await;
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unknown command",
        ));
    }

    let server = mira::Server::from_env()?;
    #[cfg(feature = "surrealdb")]
    if !server.is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the SurrealDB reference profile requires loopback HTTP",
        ));
    }
    let app = mira::router();
    #[cfg(feature = "surrealdb")]
    let app = app.merge(database::router().await?);

    server.serve(app).await
}
