use axum::{
    body::{Bytes, to_bytes},
    extract::Request,
    http::StatusCode,
    routing::post,
};

use super::Server;

#[tokio::test]
#[ignore = "run through crates/mira/tests/shutdown.py"]
async fn shutdown_fixture() {
    async fn upload(request: Request) -> Result<Bytes, StatusCode> {
        to_bytes(request.into_body(), 32)
            .await
            .map_err(|_| StatusCode::BAD_REQUEST)
    }

    let app = crate::router().route("/upload", post(upload));
    Server::from_env()
        .unwrap()
        .serve_with_graceful_shutdown(app)
        .await
        .unwrap();
}
