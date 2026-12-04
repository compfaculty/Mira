#![forbid(unsafe_code)]

use std::{
    io,
    net::{Ipv4Addr, SocketAddrV4},
};

use tokio::net::TcpListener;

#[cfg(feature = "surrealdb")]
mod database;
#[cfg(feature = "surrealdb")]
mod items;
#[cfg(feature = "surrealdb")]
mod migrations;
#[cfg(feature = "surrealdb")]
mod sessions;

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

    let app = mira::router();
    #[cfg(feature = "surrealdb")]
    let app = app.merge(database::router().await?);

    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 3000);
    let listener = TcpListener::bind(address).await?;
    axum::serve(listener, app).await
}
