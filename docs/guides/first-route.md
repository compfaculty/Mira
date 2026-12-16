## Add your first route

Imagine a client that needs to know which API version it can call. Give it a public endpoint at `GET /version`. Keep `/healthz` for the process monitor. This exercise uses the default build of a generated app and the dependencies already in its manifest.

Append this function to `src/main.rs`, outside `main`. The feature guard matches the default server branch.

```rust
#[cfg(not(feature = "surrealdb"))]
fn app() -> axum::Router {
    use axum::routing::get;

    mira::router()
        .route("/version", get(|| async { "v1" }))
        .route("/double/{n}", get(double))
}

#[cfg(not(feature = "surrealdb"))]
async fn double(
    axum::extract::Path(n): axum::extract::Path<u32>,
) -> Result<String, axum::http::StatusCode> {
    n.checked_mul(2)
        .map(|value| value.to_string())
        .ok_or(axum::http::StatusCode::UNPROCESSABLE_ENTITY)
}
```

In `main`, change **only** `.serve_with_graceful_shutdown(mira::router())` to `.serve_with_graceful_shutdown(app())`. Leave the call to `mira::router()` inside `app` alone. It supplies the original health check.

Run `cargo run --locked` and try these requests in another terminal.

```sh
base=http://127.0.0.1:3000
curl -i "$base/version"            # 200, v1
curl -i "$base/double/21"          # 200, 42
curl -i "$base/double/abc"         # 400
curl -i "$base/double/2147483648"  # 422
curl -i -X POST "$base/version"    # 405
```

The second route shows where to validate input. Axum parses the path segment into a `u32` before calling the handler. The text `abc` fails there. The number 2147483648 fits, but doubling it would overflow. The handler detects that case with `checked_mul`.

### Test without opening a port

Append this module to the same file. Stop the server with Ctrl+C and run `cargo test --locked`. Look for `tests::public_routes` in the output. Each request goes straight to the router through Tower. A failure here points to routing or handler behavior. Listener and TLS settings are outside this test.

```rust
#[cfg(all(test, not(feature = "surrealdb")))]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn public_routes() {
        for (method, path, status, expected) in [
            ("GET", "/healthz", 200, Some("ok")),
            ("GET", "/version", 200, Some("v1")),
            ("GET", "/double/21", 200, Some("42")),
            ("GET", "/double/abc", 400, None),
            ("GET", "/double/2147483648", 422, None),
            ("POST", "/version", 405, None),
            ("GET", "/missing", 404, None),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let response = super::app().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{method} {path}");
            if let Some(text) = expected {
                let body = to_bytes(response.into_body(), 128).await.unwrap();
                assert_eq!(body.as_ref(), text.as_bytes(), "{path}");
            }
        }
    }
}
```

### Where should the next route go?

Enabling `surrealdb` or `totp` switches startup to `src/database.rs`. The two routes above disappear in those builds. For a public endpoint shared across builds, move the handler and router function into a common module and use that router in both server branches. Keep a single registration of `/healthz`.

For private data, follow `src/items.rs`. Register the route inside the router passed to `policy.protect`, require the session extractor, and scope the database operation to its owner. The request policy alone does not authenticate the caller. Test with a second account before trusting the result.
