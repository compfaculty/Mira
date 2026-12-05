#![forbid(unsafe_code)]

use std::io;

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    mira::Server::from_env()?.serve(mira::router()).await
}
