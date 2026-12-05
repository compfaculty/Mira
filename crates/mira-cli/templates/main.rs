#![forbid(unsafe_code)]

use std::{io, net::Ipv4Addr};

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 3000)).await?;
    axum::serve(listener, mira::router()).await
}
