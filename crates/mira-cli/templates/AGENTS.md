# Application conventions

Compose application routes with `mira::router()` in `src/main.rs`. Keep liveness at `/healthz` independent of external services. Bind to loopback for local development.

Run `cargo test --locked --offline` after generating the lockfile. Use the HTTP check in README.md to verify the running application.
