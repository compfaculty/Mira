# Learn Mira by running an app

Run commands from the checkout root with the pinned Rust toolchain. Start one app at a time. Each listens on `http://127.0.0.1:3000` by default. Use that exact address in the browser and stop the server with Ctrl+C before switching apps.

| Start here | What to try | Storage |
| --- | --- | --- |
| [Task REST API](rest-api/) | Create, update and filter tasks with curl | In memory |
| [Authentication service](auth-service/) | Register a user, keep a session cookie and revoke it | SurrealDB |
| [Folio bookstore](bookstore/) | Shop, simulate a payment and ship an order in the admin | SurrealDB |
| [Reference app](../README.md#quickstart) | Explore the framework integration, deployment profiles and CLI scaffold | Optional SurrealDB |

The three tutorials run independently. The bookstore embeds its own account routes. It never calls the auth service. [Shared support](support/src/lib.rs) compiles the reference session, password budget and authenticator modules and adds registration and profile lookup. These are unpublished example components. Application models and checkout rules stay in the bookstore.

## Database setup

Skip this section for the REST API. For the other two examples use the [reviewed patched SurrealDB 4.0.1 build](../docs/adr/0004-baseline-selection.md) in an isolated local environment. The server binary is a separate prerequisite. Follow the [reference database precautions](../README.md#surrealdb-reference-profile) and use only synthetic data. Bind the WebSocket listener to **127.0.0.1:8800** for these examples. Set `MIRA_SURREAL_BIN` to the retained executable and supply `SURREAL_USER` and `SURREAL_PASS` through a secret manager. Run the server in a separate data directory outside the checkout.

```sh
printf '%s  %s\n' fcd3daedd6153c53da44846da549ff5ba1d80d6694a3b20afde400124282d0f6 "$MIRA_SURREAL_BIN" | sha256sum --check --strict &&
  SURREAL_TELEMETRY_PROVIDER=none "$MIRA_SURREAL_BIN" start --bind 127.0.0.1:8800 \
    --deny-net --deny-http=mcp --deny-experimental=surrealism \
    --deny-funcs=string::html::sanitize 'surrealkv://mira-examples.db?sync=every'
```

| App | Namespace and database | Cargo package |
| --- | --- | --- |
| Auth | `mira_auth` | `mira-example-auth` |
| Bookstore | `mira_bookstore` | `mira-example-bookstore` |

1. Using an operator client, create the chosen namespace and a database with the same name. Create a database-scoped migration user with the OWNER role. Use separate passwords for the two databases. Start with these statements for auth.

   ```surql
   DEFINE NAMESPACE mira_auth;
   USE NS mira_auth;
   DEFINE DATABASE mira_auth;
   USE DB mira_auth;
   ```

   For the bookstore substitute `mira_bookstore` in all four places. In the selected database, use your administrative client's user-management interface to create `migrator` with the OWNER role. SurrealDB 4.0.1 requires a literal in the password clause of `DEFINE USER`. Keep secrets out of command history and source files.

2. Supply `MIRA_MIGRATION_USER` and `MIRA_MIGRATION_PASSWORD` only to migration and seed processes. Run the app's documented `migrate` command. Versioned migrations run once per database. The shared baseline includes the reference item table, but neither app mounts item routes.

3. In the selected database, provision the runtime service record once through the operator client. Bind a new random service password as `$password`.

   ```surql
   CREATE ONLY mira_service:reference SET password_hash = crypto::argon2::generate($password);
   ```

4. Serve from a separate terminal with `MIRA_DB_PASSWORD` set to that service password. The bookstore also needs a persistent encryption key. Keep migration credentials out of this process. Check `curl --fail http://127.0.0.1:3000/readyz` for `ready` and `/healthz` for process liveness.

The apps use the same local cookie name as the reference app. Sign out before switching or use separate browser profiles. Each database verifies its own sessions. The runtime identity can read password hashes for database-side verification. Protect its credentials and never give them to a browser.

## Reproduce the live tests

On an isolated Linux ARM64 runner, set `SURREAL` to the absolute path of the verified server executable. Leave ports 3000 and 8800 free. The harness starts a temporary database, migrates twice, generates separate credentials and tears down both processes. Use Python 3.11 or later.

```sh
cargo build --locked -p mira-example-auth -p mira-example-bookstore --features surrealdb
python3 -B examples/tests/live.py "$SURREAL" target/debug
```

Expect `auth passed` followed by `bookstore passed`. The private-fixture CI job runs the same checks with external networking disabled.
