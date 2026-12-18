# A task API in one Rust file

Start with [main.rs](src/main.rs). Mira supplies the server, graceful shutdown and health route. Axum extracts typed request data, and the handlers share a bounded map. This example is public to local clients and refuses non-loopback server modes.

```sh
cargo run --locked -p mira-example-rest-api
```

In a second terminal, try this sequence against a fresh process. Two sample tasks already exist.

```sh
tasks=http://127.0.0.1:3000/api/v1/tasks
curl -sS "$tasks?offset=0&limit=1"
curl -i "$tasks" -H 'Content-Type: application/json' \
  -d '{"title":"Read a chapter","description":"Start with chapter one"}'
curl -sS "$tasks/3"
curl -sS -X PATCH "$tasks/3" -H 'Content-Type: application/json' -d '{"completed":true}'
curl -sS "$tasks?completed=true"
curl -i -X DELETE "$tasks/3"
curl -i "$tasks/3"
```

Creation returns 201 and a Location header. The filtered list contains just task 3. Deletion returns 204 and the final GET returns 404 with `{"error":"task not found"}`. Each task has an integer ID, title, description, completion flag and Unix timestamps in seconds.

- GET lists in ID order, filtering before offset and limit. The default limit is 20 and the maximum is 100.
- POST requires a nonblank title up to 120 bytes. Descriptions may use up to 1,024 bytes. PATCH changes only supplied fields. An empty patch returns 422.
- The store holds at most 10,000 rows. A short mutex guard covers each read or mutation. No handler holds a lock across an await. Restarting restores the initial two tasks.

Run `cargo test --locked -p mira-example-rest-api` to exercise the router without a network listener. Try adding a priority field and a test that combines priority and completion filters.
