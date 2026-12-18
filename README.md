# Mira

**A Rust web framework for self-hosted applications.**

[![CI status on main](https://github.com/compfaculty/Mira/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/compfaculty/Mira/actions/workflows/ci.yml?query=branch%3Amain)
[![Core line coverage snapshot 100%](.github/badges/coverage.svg)](plans/status.md#mira-core-coverage-snapshot)
[![Rust 1.100.0](.github/badges/rust.svg)](rust-toolchain.toml)
[![Development milestone M4 — Durable execution](.github/badges/milestone.svg)](plans/status.md)

[How to use Mira](START_HERE.md) · [Quickstart](#quickstart) · [Development](#development) · [Architecture](docs/03-architecture.md) · [Roadmap](plans/roadmap.md)

Mira aims to bring routing, persistence, authentication, administration, and background execution into one Rust framework. AI agents are planned as an optional runtime profile.

> [!NOTE]
> Mira is in early development. The Axum reference app supports opt-in SurrealDB migrations, authenticated CRUD and a server-rendered admin interface with two-factor sign-in. The separate `mira-execution` crate supports [durable jobs and workflows](docs/specs/execution.md) with lease recovery and persisted event waits. [Baseline decision](docs/adr/0004-baseline-selection.md)

**New to Mira?** [Create a service](START_HERE.md#create-an-app), [write and test your first routes](docs/guides/first-route.md), [work with private items](docs/guides/items.md), or [see what happens when a worker stops](docs/guides/jobs.md).

## Runnable examples

Try the REST API with `./examples/demo rest-api`. [Docker Compose quickstart](examples/docker/) covers the bookstore and authentication demos too.

Start with the [task REST API](examples/rest-api/) for a database-free service, follow the [session auth tutorial](examples/auth-service/) or run the [Folio bookstore](examples/bookstore/) to try customer checkout and two-factor administration. [Compare the examples and setup](examples/).

Explore the [authentication cookbook](examples/auth/) for notebook roles, JWT rotation, account recovery, authenticator MFA and scoped API keys. Each recipe has a runnable client and live integration tests.

## Quickstart

From the repository root, run the reference app with Rustup. The workspace pins the Rust toolchain.

```sh
cargo run --locked -p mira-reference-app
```

In another terminal, check process liveness over loopback.

```sh
curl --fail http://127.0.0.1:3000/healthz
```

The endpoint returns `ok`.

### Scaffold a minimal app

Build the CLI from the Mira checkout, then run it from the directory where you want the new app. This example creates a sibling directory next to the checkout.

```sh
MIRA_ROOT="$(pwd -P)"
cargo build --locked -p mira-cli
cd ..
"$MIRA_ROOT/target/debug/mira" new my-service --mira-path "$MIRA_ROOT/crates/mira"
cd my-service
cargo run
```

The generated app serves the same `/healthz` endpoint on port 3000. Stop the reference app first if it is using that port. The generated manifest uses an absolute path to the local Mira crate. Commit the generated `Cargo.lock` to repeat builds with `cargo run --locked`. Once the toolchain, registry index, and dependencies are cached, you can generate the lockfile and build offline. See the generated README for those commands.

`mira new` creates a new directory in the current working directory and refuses existing destinations. Use a name of up to 64 lowercase ASCII letters, digits, or hyphens, beginning with a letter. Cargo reserves `build`, `deps`, `examples`, and `incremental`. A filesystem error after directory creation can leave a partial scaffold. Inspect that directory before retrying.

The generated README also includes first-admin setup for the optional `totp` profile. It uses the same login, enrollment, recovery, reset, and admin guard as the [loopback reference app](#verify-administrator-access). The profile uses a dedicated SurrealDB namespace and database named after the generated package.

### Serve HTTPS with your certificates

Use direct HTTPS in the generated app or the default reference app. Supply a PEM chain with the server certificate first and any intermediates after it, and one unencrypted PEM private key readable only by the service account. Use the DNS name or IP address that clients will request and that appears in the certificate's subject alternative names.

```sh
MIRA_HTTP_MODE=https \
MIRA_TLS_CERT=/path/to/fullchain.pem \
MIRA_TLS_KEY=/path/to/privkey.pem \
MIRA_TLS_SERVER_NAME=127.0.0.1 \
MIRA_TLS_CA=/path/to/local-ca.pem \
cargo run --locked -p mira-reference-app
```

For a generated app, run `cargo run --locked` from its project directory. The example uses a private CA and a certificate for the loopback IP. Omit `MIRA_TLS_CA` to validate the chain against the bundled public trust roots. Set `MIRA_HTTPS_BIND` to a socket address to change the default bind of `127.0.0.1:3443`.

```sh
curl --fail --cacert /path/to/local-ca.pem https://127.0.0.1:3443/healthz
```

Mira checks the chain, validity dates, server identity, and key match before opening a listener. A rejected configuration exits with an error. Restart the app after replacing certificate files. With no HTTPS settings, select `MIRA_HTTP_MODE=loopback` or omit the mode to serve development HTTP on `127.0.0.1:3000`. The SurrealDB profiles also support [direct HTTPS with authenticated sessions](#run-the-totp-admin-flow-over-https).

### Try automatic certificates with Let's Encrypt staging

Enable the `acme` Cargo feature and select `MIRA_HTTP_MODE=acme`. On Unix, create a state directory owned by the app account with mode `0700`. Point a DNS name you control at the host and route public TCP 80 and 443 to Mira. The app listens on `0.0.0.0:80` and `0.0.0.0:443` by default. Set `MIRA_ACME_HTTP_BIND` and `MIRA_HTTPS_BIND` if your host forwards those public ports to unprivileged local ports. [Let's Encrypt HTTP-01](https://letsencrypt.org/docs/challenge-types/#http-01-challenge)

After accepting the subscriber terms, run the app with the staging issuer roots in a PEM bundle. Apply that trust bundle only to the test client and app. [Let's Encrypt staging environment](https://letsencrypt.org/docs/staging-environment/)

```sh
MIRA_HTTP_MODE=acme \
MIRA_ACME_ACCEPT_TOS=1 \
MIRA_TLS_SERVER_NAME=app.example.org \
MIRA_TLS_CA=/path/to/staging-roots.pem \
MIRA_ACME_STATE_DIR=/path/to/private-acme-state \
cargo run --locked -p mira-reference-app --features acme
```

Replace `app.example.org` with your DNS name. For a generated app, run `cargo run --locked --features acme` from that project. Before issuance, HTTP only answers the pending challenge. With a valid certificate it redirects other requests to the configured HTTPS hostname. The app reuses its saved account and certificate after restart. Renewal retries leave the current certificate in service until expiry. At expiry, Mira ends TLS connections and stops redirecting HTTP until a verified replacement is available.

This mode targets staging. Public staging validation with an operator-owned hostname is required before enabling production issuance.

### Serve behind a reverse proxy

Terminate TLS at the reverse proxy and forward HTTP to Mira's private backend. Set `MIRA_PUBLIC_ORIGIN` to the public HTTPS origin, including a non-default port if used. List the proxy's exact TCP source IP addresses in `MIRA_TRUSTED_PROXIES`, separated by commas. The backend defaults to `127.0.0.1:3000`.

```sh
MIRA_HTTP_MODE=proxy \
MIRA_PUBLIC_ORIGIN=https://app.example.org \
MIRA_TRUSTED_PROXIES=127.0.0.1 \
cargo run --locked -p mira-reference-app
```

For a generated app, use `cargo run --locked`. If the proxy runs on another host, set `MIRA_PROXY_BIND` to the private backend address and restrict ingress to the listed proxies. With a loopback proxy, every process that can connect from the listed loopback address shares that trust boundary.

Configure the proxy to overwrite `X-Forwarded-Proto` with `https` or `http` from its client connection and `X-Forwarded-Host` with the public authority. Send one value for each header. Mira admits requests from a listed peer with HTTPS metadata matching the configured origin and strips forwarding headers before routing. Other requests with a path receive a 308 to the configured HTTPS origin with their path and query preserved. Run with `--features totp` to use the [TOTP admin flow](#run-the-totp-admin-flow-over-https) behind the proxy.

### Stop the server gracefully

Send Ctrl-C or, on Unix, SIGTERM to the running app. The reference app and generated apps close their listeners and give active requests up to ten seconds to finish. In ACME mode both the HTTPS and HTTP-01 listeners close, and certificate issuance or renewal stops. [Shutdown contract](docs/specs/web-foundations.md#https)

### SurrealDB reference profile

On Linux ARM64, set `MIRA_SURREAL_BIN` to the retained executable from ADR 0004. Verify its SHA-256 before starting it. Supply `SURREAL_USER` and `SURREAL_PASS` through your local secret manager for the operator account.

```sh
printf '%s  %s\n' fcd3daedd6153c53da44846da549ff5ba1d80d6694a3b20afde400124282d0f6 "$MIRA_SURREAL_BIN" | sha256sum --check --strict &&
  SURREAL_TELEMETRY_PROVIDER=none "$MIRA_SURREAL_BIN" start --bind 127.0.0.1:8000 \
    --deny-net --deny-http=mcp --deny-experimental=surrealism \
    --deny-funcs=string::html::sanitize 'surrealkv://mira-reference.db?sync=every'
```

Using the operator account, define the `mira_reference` namespace and the `mira_reference` database within it. Create a database-scoped user with the `OWNER` role for migrations. Supply that user's credentials as `MIRA_REFERENCE_MIGRATION_USER` and `MIRA_REFERENCE_MIGRATION_PASSWORD` in the migration process.

```sh
cargo run --locked -p mira-reference-app --features surrealdb -- migrate
```

Run migrations before starting the app. The command applies [the migrations](examples/reference-app/migrations/) in version order and records each version in the same transaction as its changes. A successful rerun skips applied versions. Append new versions without editing applied files. On the first upgrade from the manually provisioned readiness profile, migration 0001 records that baseline and sets the readiness record to `true`.

Provision the runtime identity through your administrative client in the same database. Bind a new service password as `$password` to the query below. Keep the password out of migration files and command history.

```surql
CREATE ONLY mira_service:reference SET password_hash = crypto::argon2::generate($password);
```

Run the app in a separate process with `MIRA_REFERENCE_DB_PASSWORD` set to this service password. Existing Viewer credentials need to be replaced with the provisioned service password for this profile. Both services bind to IPv4 loopback by default and the app connects to the database over a local WebSocket.

```sh
cargo run --locked -p mira-reference-app --features surrealdb
```

`GET /readyz` on port 3000 returns `200 ready` when it can read the seeded `mira_probe:ready` record. An absent record or failed read returns `503 database unavailable`. `GET /healthz` reports process liveness. Startup fails if database authentication or connection setup fails. The default profile runs without SurrealDB.

### Reference app sign-in

After applying migration 0003, provision users through your administrative client. Bind `$username` and `$password` through that client. Usernames contain up to 64 lowercase ASCII letters, digits, underscores, or hyphens. Let SurrealDB generate each user's record ID so that replacing a username creates a distinct identity.

```surql
CREATE ONLY mira_user SET username = $username, password_hash = crypto::argon2::generate($password);
```

`POST /login` takes JSON with `username` and `password` and sets an HttpOnly, SameSite=Strict cookie. The password must fit in 256 UTF-8 bytes. Sessions expire after 30 minutes, and a new login replaces that user's prior session. `POST /logout` revokes the presented session and clears the cookie. Loopback HTTP allows one password verification attempt per second per app process. For requests admitted by the limiter, the database checks the account's Argon2 hash or a fallback hash with the same default cost as the provisioning command. A wrong password and an unknown username receive the same 401 response. The database service identity can read user password hashes for database-side verification, so protect its credential alongside the operator credential.

Apply migration `0009_login_rate_limit` before serving HTTPS authentication traffic. In direct TLS, ACME, and trusted reverse-proxy modes, sign-in, authenticator enrollment, and factor reset share the same password budgets in SurrealDB. Bursts allow up to eight attempts across the database and five per username bucket. The global budget refills one attempt per 100 ms and each username bucket refills one per 12 seconds. Limits survive restarts. A limited request receives a non-cacheable `429 Too Many Requests` with `Retry-After: 12`. A missing or unavailable budget returns `503 Service Unavailable` before password verification. Trusted loopback HTTP uses a shared process-local gate of one password attempt per second. [Rate limit scope and deployment behavior](docs/specs/web-foundations.md#https-login-rate-limits)

Use the literal origin `http://127.0.0.1:3000` and send it as the `Origin` header on login, logout, and item mutations. This loopback HTTP profile assumes trusted local services, including other ports on that host. Keep it off reverse proxies and shared hosts. A request already admitted with a valid session may finish after concurrent logout or session rotation.

- `POST /items` accepts JSON such as `{"title":"Example"}` and returns 201 with the generated `id` and `title`. The signed-in user becomes the owner.
- `GET /items/{id}` returns the item.
- `PUT /items/{id}` replaces its title and returns the updated item.
- `DELETE /items/{id}` removes the item and returns 204.

Titles are trimmed and must contain 1 to 100 characters. Requests without a valid session return 401. Absent items, ownerless items from M2-01, and items owned by another user return 404. An operator can assign owners to legacy records through the administrative client. A database failure or timeout returns 503. A timed-out write can still commit, so check its outcome before retrying.

To run the session denial-path test, provision synthetic users `alice` and `bob` in a disposable instance. Set `MIRA_TEST_ALICE_PASSWORD` and `MIRA_TEST_BOB_PASSWORD`, then run this command from the repository root with the app running on loopback.

```sh
python3 -B examples/reference-app/tests/session_http.py
```

Run the HTTPS rate-limit regression against a freshly migrated disposable database using the same fixture credentials. The script starts two copies of the supplied binary, then restarts the app to verify persistence and refill.

```sh
python3 -B examples/reference-app/tests/login_rate_limit.py /path/to/app-binary
```

### Enroll an authenticator app

Apply all reference database migrations, including 0010, then run the loopback app with `--features totp`. Supply `MIRA_REFERENCE_DB_PASSWORD` as usual and provide `MIRA_REFERENCE_TOTP_KEY` through your secret manager. Use a dedicated random 32-byte key encoded as 64 hexadecimal characters and retain it across restarts.

```sh
cargo run --locked -p mira-reference-app --features totp
```

Sign in and send your session cookie and the app's exact Origin on both requests. The default loopback origin is `http://127.0.0.1:3000`.

1. Send `POST /totp/enroll` with a JSON `password` field to verify your password again. The 201 response contains `enrollment_id`, a locally rendered `qr_svg`, and a manual `setup_key`. View the SVG locally and scan it with your authenticator, or enter the setup key. Treat both as credentials. The response uses `Cache-Control: no-store`.
2. Send `POST /totp/enroll/confirm` with the `enrollment_id` and the six-digit `code` as JSON strings. A valid code activates the factor and returns 200 with a JSON `recovery_codes` array of eight single-use codes. Save them from this one-time, non-cacheable response. The database stores only their hashes. Invalid codes return 422. Pending enrollment expires after five minutes or five confirmation attempts. Start again with your password if it expires or you sign in again.

Activation invalidates the password-only cookie. Sign in again and complete the authenticator challenge with a code from a later time step or a recovery code. Enrollments created before migration 0006 continue to use TOTP. Reset and enroll again to get recovery codes for those accounts.

### Sign in with an authenticator app

1. Send `POST /login` with your username and password. An enrolled account receives 202 and a five-minute pending cookie. The pending cookie can verify a code or sign out. Protected routes require a completed session.
2. Send `POST /login/totp` with the pending cookie, the app's Origin header, and a JSON `code` string containing six digits. Success returns 204 with a rotated cookie valid for 30 minutes. Invalid or previously accepted time steps return 422. A missing, expired, or exhausted pending session returns 401. Sign in with your password again after five verification attempts or five minutes.

Verification accepts the current 30-second step or either adjacent step. Each successful TOTP verification persists its step, and subsequent TOTP verifications must use a newer step. Opening another challenge uses the login budget for the configured transport. Enrolled accounts require a build with `--features totp` for new sign-ins.

To use a recovery code, send `POST /login/recovery` with the pending cookie, the app's Origin header, and a JSON `code` string containing one of the 32-character lowercase hexadecimal codes. Success returns 204 and a rotated session cookie. Invalid or spent codes return 422. Both methods share the five-attempt budget for the pending cookie. The successful transaction deletes the spent hash and records the account and redemption time in the recovery audit table.

### Reset an authenticator factor

Send `POST /totp/reset` with the current completed or pending session cookie, the app's Origin header, and a JSON `password` string plus exactly one of `totp_code` or `recovery_code`. Use a TOTP code from a step newer than the last accepted step or an unused recovery code. A reset from a pending session shares that session's five-attempt budget.

Success returns 204, clears the cookie, and revokes the account's session, authenticator factor, and all remaining recovery codes. Sign in with the password to enroll a new factor and receive new recovery codes. The reset records the account and time in the reset audit table.

Run the enrollment, sign-in, recovery, and reset regression with fresh synthetic `alice` and `bob` accounts using the disposable session test fixture.

```sh
python3 -B examples/reference-app/tests/totp_http.py
```

### Verify administrator access

The `totp` profile mounts a server-rendered admin at `/admin`. An operator grants membership through the administrative database client. Bind `$user_id` to the intended user's `mira_user` record ID.

```surql
UPDATE ONLY $user_id SET is_admin = true;
```

The account can sign in with its password to enroll an authenticator. Admin access starts after a completed second-factor sign-in using TOTP or a recovery code from the active enrollment. GET and HEAD return 200 for an authorized session and 401 for missing, password-only, pending, revoked, or non-admin sessions. Set `is_admin = false` to revoke access on subsequent requests. The reference app provisions no administrator automatically.

Apply migration 0010 before serving the admin. Open **Items** from the index to search, filter, sort, create, edit, or delete your own records. Titles follow the existing item validation. The authenticated owner is assigned on create and is fixed for admin edits. Mutation and metadata-only audit writes commit together.

Run the disposable admin regression against the reference app or a generated app with `totp` enabled. Use fresh synthetic `alice` and `bob` users with `is_admin = true` only for `alice`. Set the fixture passwords as in the session test.

```sh
python3 -B examples/reference-app/tests/admin_http.py
```

The CRUD regression provisions and migrates its own disposable SurrealDB 4.0.1 database. Run it with both loopback ports 3000 and 8000 free.

```sh
python3 -B examples/reference-app/tests/admin_crud_http.py /path/to/surreal target/debug/mira-reference-app
python3 -B examples/reference-app/tests/admin_crud_http.py /path/to/surreal target/debug/mira-reference-app --upgrade
```

### Run the TOTP admin flow over HTTPS

For [ACME HTTPS](#try-automatic-certificates-with-lets-encrypt-staging), start the generated or reference app with `--features totp,acme`. Use `https://<MIRA_TLS_SERVER_NAME>` as the public origin. Public HTTPS uses port 443 even when it forwards to a different local `MIRA_HTTPS_BIND` port. The HTTP listener serves ACME challenges and redirects to HTTPS after a certificate becomes available.

For [supplied certificates](#serve-https-with-your-certificates) or [reverse-proxy HTTPS](#serve-behind-a-reverse-proxy), start the app with `--features totp`. With a supplied certificate, the client URL uses the certificate name and fixed listener port, such as `https://127.0.0.1:3443`. Behind a proxy, use `MIRA_PUBLIC_ORIGIN` and keep the backend link private and reachable only from the configured proxies. Send the public HTTPS origin on POST requests, omitting the port for 443.

HTTPS login, second-factor completion, logout, and reset use the host-only `__Host-mira_session` cookie with `Secure`, `HttpOnly`, and `SameSite=Strict`. Loopback sessions and HTTPS sessions use separate token digests. Sign in again when switching transport. Only a completed second-factor session bound to the active enrollment can authorize an administrator.

To run the admin HTTP regression over a disposable TLS listener, set `MIRA_TEST_AUTH_ORIGIN` to its HTTPS origin and `MIRA_TEST_TLS_CA` to the synthetic CA bundle.

On Linux, run the proxy regression against a TOTP-enabled binary with the same disposable database, synthetic admin and member accounts, and service credentials. The test starts a local TLS edge and uses separate loopback source addresses for the trusted proxy and direct backend client.

```sh
python3 -B crates/mira/tests/proxy.py /path/to/app-binary --auth
```

Run the ACME auth regression with a generated binary built with `--features totp,acme` and the same disposable database and synthetic accounts. Use an isolated environment with external network access disabled. The fixture creates its own CA and verifies the HTTP listener both before and after a valid cached certificate becomes available.

```sh
python3 -B crates/mira/tests/acme_auth.py /path/to/app-binary
```

To test live issuance and sign-in in the same generated process, run the following in an isolated Linux environment with loopback available and external network access disabled. Use the pinned Rust toolchain with cached Cargo dependencies, OpenSSL, the Pebble v2.10.3 binaries, and the verified SurrealDB 4.0.1 binary. The fixture starts its own database on `127.0.0.1:8000`, which must be free.

```sh
python3 -B crates/mira/tests/acme_pebble_auth.py \
  /path/to/pebble /path/to/pebble-challtestsrv /path/to/surreal
```

The test uses a temporary build configured for the loopback Pebble directory and its API trust root. It starts with empty ACME state, verifies the issued leaf over TLS, and checks Secure session cookies and admin access before and after second-factor verification.

The separate **Live Pebble TOTP integration** CI job runs on pushes to `main` and same-repository pull requests. Set the `MIRA_SURREAL_FIXTURE_URL` Actions secret to the GitHub release asset API URL for the raw patched Linux ARM64 executable from [ADR 0004](docs/adr/0004-baseline-selection.md). Set the `MIRA_SURREAL_FIXTURE_APP_CLIENT_ID` Actions variable and `MIRA_SURREAL_FIXTURE_APP_PRIVATE_KEY` Actions secret for a private GitHub App installed only on `compfaculty/mira-ci-fixtures` with read-only Contents access. Each job mints its own short-lived download token, verifies all fixture digests, fetches locked Cargo dependencies, then runs the build and integration in a container with loopback only.

## Development

CI checks formatting, runs Clippy with warnings denied, runs locked workspace tests and builds a fresh standalone app on Ubuntu. Run the same checks locally.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo fetch --locked
cargo build --locked --offline -p mira-cli
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
```

The scaffold check needs Python 3.11 or newer and port 3000 free. It verifies a fresh lockfile, loopback liveness and the generated README tutorial.

The [coverage snapshot](plans/status.md#mira-core-coverage-snapshot) measures the core library at the M1 baseline. See the [quality and release gates](docs/05-quality.md) for the broader verification plan.

## Project documentation

- **Design** · [Vision](docs/01-vision.md), [requirements](docs/02-requirements.md), [architecture](docs/03-architecture.md), and [decision records](docs/adr/README.md)
- **Specifications** · [Web foundations](docs/specs/web-foundations.md), [admin](docs/specs/admin.md), and [jobs, workflows, and agents](docs/specs/execution.md)
- **Project status** · [Current status](plans/status.md), [roadmap](plans/roadmap.md), and [backlog](plans/backlog.md)
- **Engineering** · [Security](docs/04-security.md), [developer experience](docs/06-developer-experience.md), and [governance](docs/07-governance.md)
- **Research** · [Baseline audit](docs/research/baseline-audit.md), [M0 findings](docs/research/baseline-report.md), [Infinity evaluation](docs/research/infinity-evaluation.md), and [sources](docs/research/sources.md)
- **Repository guidance** · [Agent instructions](AGENTS.md) and [getting started](START_HERE.md)
