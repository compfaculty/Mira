use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use tower::ServiceExt;

#[tokio::test]
async fn healthz_returns_static_liveness_response() {
    let request = Request::get("/healthz").body(Body::empty()).unwrap();
    let response = mira::router().oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(to_bytes(response.into_body(), 16).await.unwrap(), "ok");
}

#[tokio::test]
async fn healthz_rejects_post_and_unknown_paths_return_not_found() {
    for (method, path, status) in [
        (Method::POST, "/healthz", StatusCode::METHOD_NOT_ALLOWED),
        (Method::GET, "/missing", StatusCode::NOT_FOUND),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .unwrap();
        let response = mira::router().oneshot(request).await.unwrap();

        assert_eq!(response.status(), status);
    }
}
