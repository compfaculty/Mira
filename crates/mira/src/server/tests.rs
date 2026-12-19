use axum::{
    body::{Bytes, to_bytes},
    extract::Request,
    http::StatusCode,
    routing::post,
};

use super::Server;

#[tokio::test]
#[ignore = "run through python3 -B -m python.mira_tools.integration.server.shutdown"]
async fn shutdown_fixture() {
    async fn upload(request: Request) -> Result<Bytes, StatusCode> {
        to_bytes(request.into_body(), 32)
            .await
            .map_err(|_| StatusCode::BAD_REQUEST)
    }

    let app = crate::router().route("/upload", post(upload));
    let mut server = Server::from_env().unwrap();
    if server.is_loopback() {
        let port = std::env::var("MIRA_TEST_LOOPBACK_PORT").unwrap();
        server.address.set_port(port.parse().unwrap());
    }
    server.serve_with_graceful_shutdown(app).await.unwrap();
}
