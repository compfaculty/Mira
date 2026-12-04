# Mira

**A Rust web framework for self-hosted applications.**

[![CI status on main](https://github.com/compfaculty/Mira/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/compfaculty/Mira/actions/workflows/ci.yml?query=branch%3Amain)
[![Core line coverage snapshot 100%](.github/badges/coverage.svg)](plans/status.md#mira-core-coverage-snapshot)
[![Rust 1.100.0](.github/badges/rust.svg)](rust-toolchain.toml)
[![Development milestone M1](.github/badges/milestone.svg)](plans/status.md)

[Quickstart](#quickstart) · [Development](#development) · [Architecture](docs/03-architecture.md) · [Roadmap](plans/roadmap.md)

Mira aims to bring routing, persistence, authentication, administration, and background execution into one Rust framework. AI agents are planned as an optional runtime profile.

> [!NOTE]
> Mira is in early development. The Axum HTTP core serves liveness, and the reference app has an opt-in SurrealDB profile with migrations, readiness, and item CRUD. [Baseline decision](docs/adr/0004-baseline-selection.md)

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

Run the app in a separate process with `MIRA_REFERENCE_DB_PASSWORD` set to this service password. Existing Viewer credentials need to be replaced with the provisioned service password for this profile. Both services bind to IPv4 loopback and the app connects over a local WebSocket.

```sh
cargo run --locked -p mira-reference-app --features surrealdb
```

`GET /readyz` on port 3000 returns `200 ready` when it can read the seeded `mira_probe:ready` record. An absent record or failed read returns `503 database unavailable`. `GET /healthz` reports process liveness. Startup fails if database authentication or connection setup fails. The default profile runs without SurrealDB.

Use the literal origin `http://127.0.0.1:3000` for the local CRUD fixture. Its HTTP routes are available to local callers, so keep this profile off reverse proxies and shared ports.

- `POST /items` accepts JSON such as `{"title":"Example"}` and returns 201 with the generated `id` and `title`.
- `GET /items/{id}` returns the item.
- `PUT /items/{id}` replaces its title and returns the updated item.
- `DELETE /items/{id}` removes the item and returns 204.

Titles are trimmed and must contain 1 to 100 characters. Requests for an absent item return 404. A database failure or timeout returns 503. A timed-out write can still commit, so check its outcome before retrying.

## Development

CI checks formatting, runs Clippy with warnings denied, and runs locked workspace tests on Ubuntu. Run the same checks locally.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The [coverage snapshot](plans/status.md#mira-core-coverage-snapshot) measures the core library at the M1 baseline. See the [quality and release gates](docs/05-quality.md) for the broader verification plan.

## Project documentation

- **Design** · [Vision](docs/01-vision.md), [requirements](docs/02-requirements.md), [architecture](docs/03-architecture.md), and [decision records](docs/adr/README.md)
- **Specifications** · [Web foundations](docs/specs/web-foundations.md), [admin](docs/specs/admin.md), and [jobs, workflows, and agents](docs/specs/execution.md)
- **Project status** · [Current status](plans/status.md), [roadmap](plans/roadmap.md), and [backlog](plans/backlog.md)
- **Engineering** · [Security](docs/04-security.md), [developer experience](docs/06-developer-experience.md), and [governance](docs/07-governance.md)
- **Research** · [Baseline audit](docs/research/baseline-audit.md), [M0 findings](docs/research/baseline-report.md), [Infinity evaluation](docs/research/infinity-evaluation.md), and [sources](docs/research/sources.md)
- **Repository guidance** · [Agent instructions](AGENTS.md) and [original research prompt](START_HERE.md)
