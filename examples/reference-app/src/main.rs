#![forbid(unsafe_code)]

use std::{
    io,
    net::{Ipv4Addr, SocketAddrV4},
};

use tokio::net::TcpListener;

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 3000);
    let listener = TcpListener::bind(address).await?;
    axum::serve(listener, mira::router()).await
}
