# Authentication cookbook

[Docker Compose](../docker/README.md#try-authentication) can run the server and walkthrough client together using the approved local database executable.

These five runnable Rust applications extend the [session service](../auth-service/) with one authentication or authorization decision each. Start with the question your application needs to answer.

| Question | Recipe | Binary | Namespace and database |
| --- | --- | --- | --- |
| Who can edit this notebook? | [Roles and permissions](rbac/) | `auth-rbac` | `mira_rbac` |
| Can this client refresh its access? | [JWT and rotation](jwt/) | `auth-jwt` | `mira_jwt` |
| Who controls this mailbox? | [Email verification and password reset](account-recovery/) | `auth-account-recovery` | `mira_recovery` |
| Has this session completed a second factor? | [Authenticator MFA](mfa/) | `auth-mfa` | `mira_mfa` |
| What can a machine credential do? | [Scoped API keys](api-keys/) | `auth-api-keys` | `mira_api_keys` |

## Try a recipe with disposable data

Run from the checkout root on an isolated Linux ARM64 runner with the pinned Rust toolchain, Python 3.15+ and the [verified patched SurrealDB binary](../../docs/adr/0004-baseline-selection.md). Set `SURREAL` to its absolute path. Leave loopback ports 3000 and 8800 free. No external accounts, email delivery or paid APIs are involved.

```sh
cargo build --locked -p mira-auth-cookbook --features surrealdb
uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.examples.live_auth "$SURREAL" target/debug --walkthroughs rbac
```

The [runner](../../python/mira_tools/integration/examples/live_auth.py) starts a disposable database, applies migrations twice, creates separate migration and runtime credentials, launches the selected binary, runs the [Python client](../../python/mira_tools/examples/client.py) and stops the processes. Omit `rbac` to try all five. The client prints HTTP statuses and intentionally exercises denials. Credentials stay in memory except for the recovery recipe's private test mailbox.

## Run a server yourself

1. Open a recipe above. Run its `init` command once and edit the generated `.env` beside that recipe's `main.rs`. [Local file instructions](../README.md#local-environment-files)
2. Follow [database setup](../README.md#database-setup) with the namespace in the table. Use the recipe's `migrate` command after creating the migration account.
3. Provision the runtime record, save its password in the same file and run `serve`. Run `client` from a second terminal. Each run adds synthetic users. Stop the server with Ctrl+C before switching recipes.

Each binary uses [shared startup](src/lib.rs), [account support](../support/src/lib.rs) and the [reference session handlers](../reference-app/src/sessions.rs). All run on `http://127.0.0.1:3000`. Check `GET /healthz` for liveness and `GET /readyz` for database readiness. The examples accept at most 4 KiB per request and require the exact loopback Origin on every write, including bearer requests.

For manual requests, reuse the [auth service curl walkthrough](../auth-service/README.md#register-sign-in-and-revoke-the-cookie) for registration and login. Use a fresh private cookie jar per identity. A password login replaces the user's earlier session. Loopback login is limited to one attempt per second. A 429 means to pause before retrying. Never retry a token rotation blindly.

## Run the tests

```sh
cargo test --locked -p mira-auth-cookbook --features surrealdb
uv run --project python --locked --no-dev python3 -B -m python.mira_tools.integration.examples.live_auth "$SURREAL" target/debug
```

The Rust tests cover token validation without a server. The second command exercises all five binaries against real HTTP and SurrealDB, including denied requests and concurrent operations. Append a recipe name to narrow the run. The CI private-fixture job uses the same suite.

## Before adapting a recipe

These examples are intentionally loopback-only. Review TLS, credential storage, rate limits, deployment topology, cleanup of expired records, audit logging and account lifecycle together. The runtime database identity is trusted. Session logout, MFA reset, JWT revocation and API-key revocation are separate operations here. If you combine them, specify which credentials each action invalidates. The cookbook adds no public Mira authentication API.
