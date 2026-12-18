# M0 baseline selection

Date: 2026-12-02. Status: proposed. Owner approval pending. See [ADR 0004](../adr/0004-baseline-selection.md).

## Recommendation

Start Mira from a clean Axum, Tower, and Tokio core with a single self-hosted SurrealDB Community server as the default database. Keep Loco as the strongest source-import alternative and PostgreSQL as the fallback database for a separate owner decision. The owner selected SurrealDB-first for M0 evaluation. The source import, adoption, distribution terms, and initial architecture still need approval.

Loco's previous advantage was reusable SQL data infrastructure. Its lifecycle hooks and scaffolding are useful, but the first SurrealDB release would replace its SeaORM models and migrations, database session storage, PostgreSQL queue, and parts of its generator. A clean Axum start trades that adaptation work for original Mira conventions, typed persistence, migrations, protected admin, and durable jobs and workflows. Expect substantial M2–M4 work with either choice. Maintain one supported data stack for the first release. Keep Infinity an optional external runtime. [Requirements](../02-requirements.md) · [Architecture](../03-architecture.md)

The database fixtures passed on both engines. SurrealDB's native record links and indexed full-text search supported the generic workload, and file-backed SurrealKV retained workflow state across a forced restart. A partial scan of the official server executable found 17 advisory matches. The server and Rust SDK use BSL 1.1. The clean Axum option uses library dependencies and original Mira code. See ADR 0004 for the current private-use adoption gates. [Pinned SurrealDB license](https://github.com/surrealdb/surrealdb/blob/1126de4046e33b8e677fb587d700c827c0050b4a/LICENSE) · [Risk register](risk-register.md) · [ADR 0004](../adr/0004-baseline-selection.md)

## Provenance

The public GitHub release tags were resolved to full SHAs, and all eight refs were fetched into separate shallow checkouts outside Mira. Checked-out SHAs matched the ledger. GitHub's commit API reported the signature statuses below. No independent signing-key verification was performed. `git ls-files -s` returned no tracked gitlinks at these pins, and the inspected `.gitattributes` files had no Git LFS filters. Licenses listed here are upstream tree notices. The dependency inventory covers additional license findings.

| Source | Tag and commit | Root license and provenance notes |
|---|---|---|
| [Loco](https://github.com/loco-rs/loco/tree/3ddc279740ebf0516403ca8f7028ce481d616a02) | `v1.3.1` · `3ddc279740ebf0516403ca8f7028ce481d616a02` | Apache-2.0; verified; 2026-11-06 release. Recent releases published by `jondot`; history led by `kaplanelad` and `jondot`. |
| [Cot](https://github.com/cot-rs/cot/tree/278fb5d0ce1c3a5b0838d26e39eb94d8617fe9ac) | `cot-v0.8.0` · `278fb5d0ce1c3a5b0838d26e39eb94d8617fe9ac` | MIT OR Apache-2.0; verified; 2026-11-09 release. Release bot, with `m4tx` the leading human contributor by GitHub commit count. |
| [Laravel Rust core](https://github.com/laravel/rust-framework/tree/7837d40d8508957fd0e48a25d0087c851095fcc9) | `v0.1.3` · `7837d40d8508957fd0e48a25d0087c851095fcc9` | MIT; unsigned; commit 2026-12-01. Organization publishes separate core and skeleton trees. Check nested renderer attribution. |
| [Laravel Rust skeleton](https://github.com/laravel/rust/tree/d72b9cec3a1ee5917950983e35148fff3f471321) | `v0.1.2` · `d72b9cec3a1ee5917950983e35148fff3f471321` | MIT; verified; 2026-12-01 release by `taylorotwell`. |
| [Reinhardt](https://github.com/kent8192/reinhardt-web/tree/b42230fe45d03ec15c9872ecb63d46312c99e5aa) | `reinhardt-web@v0.3.25` · `b42230fe45d03ec15c9872ecb63d46312c99e5aa` | BSD-3-Clause; verified; 2026-10-20 release. Official site links this repository. `.github/CODEOWNERS` assigns broad ownership to `kent8192`. Vendored parsers carry separate notices. |
| [Axum](https://github.com/tokio-rs/axum/tree/c59208c86fded335cd85e388030ad59347b0e5ae) | `axum-v0.8.9` · `c59208c86fded335cd85e388030ad59347b0e5ae` | MIT in component directories; verified; 2026-04-14 release. Release history and contributor counts show several maintainers. |
| [Infinity](https://github.com/hydro-project/infinity/tree/97c2f06ea4715bd62577a0f25182aab88a54e76b) | `infinity-agent-core-v0.2.0` · `97c2f06ea4715bd62577a0f25182aab88a54e76b` | Apache-2.0 and `NOTICE`; unsigned; 2026-10-22 release. The notice credits parts to AWS. |
| [SurrealDB](https://github.com/surrealdb/surrealdb/tree/1126de4046e33b8e677fb587d700c827c0050b4a) | `v4.0.1` · `1126de4046e33b8e677fb587d700c827c0050b4a` | BSL 1.1; verified; 2026-11-09 release. Published Rust SDK artifact identifies the same source SHA. |

Provenance reproduction: disable Git system and global config and credential helpers, then `git init`, `git fetch --depth=1 https://github.com/OWNER/REPO.git SHA`, `git checkout --detach FETCH_HEAD`, and `git rev-parse HEAD` outside Mira. Use `git ls-files -s` for gitlinks and inspect `.gitattributes` and the actual license files. Source review followed the [audit protocol](baseline-audit.md).

## Feature gaps and ownership

| Candidate | HTTP, lifecycle, and CLI | Models, sessions, and admin | Background execution | Expected ownership cost |
|---|---|---|---|---|
| Clean Axum | Routing, typed extractors, Tower middleware and graceful shutdown. Mira adds errors, global body limits, config, health, CLI and templates. | SurrealDB-native models and migration workflow. Mira implements secure sessions and explicit admin primitives. | Implement persisted claims, attempt fencing, retries and workflow waits. | Highest initial framework code ownership. Smallest imported maintenance surface. |
| Loco | Working hooks, routes, error responses, scaffold and server/worker modes. Review scheduler command execution and body-limit coverage before reuse. | SeaORM, feature-gated cookie sessions and SQL stores. No established model-admin equivalent. SurrealDB means a new data integration and generator paths. | PostgreSQL claims use `FOR UPDATE SKIP LOCKED`; retries, heartbeat and reaper are present. Completion and failure writes lack per-attempt fencing. | Moderate reuse in web and CLI. High persistence replacement and fork upkeep. |
| Cot | Bootstrapper, router, configurable middleware, error pages, graceful drain, and CLI. | SQLx/SeaQuery migrations and tower-sessions. Existing admin registration, CRUD and pagination. Inspected default admin guard checks login; authorization, bounds and transactional audit need more work. | `Project::register_tasks` registers CLI tasks. A comparable durable queue was not established in the inspected sources. | High SurrealDB adaptation cost despite a close admin API reference. |
| Laravel Rust | Axum dispatch, app kernel, providers, request limits, session forgery protection and separate skeleton with JS assets. | SQLx-backed ORM and model lifecycle hooks; framework auth and session storage. Generic model admin remains a gap. | DB reservation uses attempt matching. Workflow storage tracks leases, steps and waits. | High fork and adapter cost. Most valuable comparison for jobs and workflows. |
| Reinhardt | Hyper server, bounded body collection, shutdown and streaming cleanup tests. Large modular workspace and CLI. | SQLx/SeaQuery, migration executor and admin with model permissions, object predicates and search. Admin updates use a database adapter and tracing-only audit. | Task worker and feature-gated backends present. SurrealDB persistence and equivalent PostgreSQL recovery semantics require work. | Highest reviewed workspace breadth and build-time review burden. |

Source evidence for the above:

- **Axum:** `axum/src/routing/mod.rs`, `axum/src/serve/mod.rs`, `axum-core/src/extract/default_body_limit.rs`, `axum/src/response/sse.rs`, and `examples/sqlx-postgres/src/main.rs`. Default extractor limits apply when the extractor participates. A global request cap is a separate middleware choice. [Pinned source](https://github.com/tokio-rs/axum/tree/c59208c86fded335cd85e388030ad59347b0e5ae)
- **Loco:** `src/boot.rs:492`, `src/app.rs:433`, `src/auth/cookies.rs:99`, `src/db/migrate.rs`, `src/bgworker/pg.rs:590` and `src/bgworker/sql.rs:194`. Cookie signing fails with the development default in production. The route hook can mount admin under Mira policy. Scaffolding tests and DB-backed queue tests are present. [Pinned source](https://github.com/loco-rs/loco/tree/3ddc279740ebf0516403ca8f7028ce481d616a02)
- **Cot:** `cot/src/project.rs:92`, `cot/src/admin.rs:45`, `cot/src/admin.rs:185`, `cot/src/admin.rs:406`, `cot/src/auth.rs:897` and `cot/src/db/migrations.rs:206`. Login rotates the session ID and logout flushes it. The default admin path reads a page size before bounding it. The migration runner applies operations before recording completion. The admin browser tests require a WebDriver. [Pinned source](https://github.com/cot-rs/cot/tree/278fb5d0ce1c3a5b0838d26e39eb94d8617fe9ac)
- **Laravel Rust:** `src/foundation/kernel.rs:34`, `crates/http/src/http/middleware/limits.rs`, `crates/http/src/session/forgery.rs`, `crates/database/src/model/lifecycle.rs`, `crates/queue/src/queue/database.rs:129`, and `crates/workflow/src/workflow/store/database.rs:139`. The skeleton enables PostgreSQL, Redis and SQS and allows a compatible `0.1` core; the research profile uses an explicit core pin. [Pinned core](https://github.com/laravel/rust-framework/tree/7837d40d8508957fd0e48a25d0087c851095fcc9)
- **Reinhardt:** `crates/reinhardt-server/src/server/http.rs`, `crates/reinhardt-admin/src/server/{list,update,audit}.rs`, `crates/reinhardt-db/src/migrations/executor.rs`, `crates/reinhardt-tasks/src/worker.rs` and `crates/reinhardt-tasks/src/backends.rs`. A Mira-owned admin update would use ordinary model validation and commit an audit entry with the mutation. Existing source tests cover filter and field validation and streaming cleanup. [Pinned source](https://github.com/kent8192/reinhardt-web/tree/b42230fe45d03ec15c9872ecb63d46312c99e5aa)

### Provisional rubric

Scores below are for the SurrealDB-first profile. Architecture reflects how much of the stack preserves the proposed boundaries. Integration reflects usable first-release foundations after replacing SQL persistence. Extensibility reflects available hooks and resulting ownership effort. We withheld aggregate ranking because security, dependency acceptance, full test evidence, and Rust quality across the complete imports remain material unknowns.

| Candidate | Architecture (25) | Integrated functionality (10) | Extensibility and ownership (5) |
|---|---:|---:|---:|
| Clean Axum | 4 | 2 | 4 |
| Loco | 3 | 3 | 3 |
| Cot | 3 | 2 | 2 |
| Laravel Rust | 3 | 3 | 2 |
| Reinhardt | 2 | 3 | 2 |

The remaining dimensions are Rust implementation quality (20), security (20), tests (15), and dependency complexity (5). The inspected paths and resolved graphs narrow scope but leave gaps in unsafe-code review, default profile behavior, dependency clearance, and full upstream tests.

## Database comparison

The [reproduction fixture](../../python/mira_tools/research/m0_record_checks.py) ran on Linux ARM64 using SurrealDB `4.0.1` with SurrealKV `sync=every` and PostgreSQL `17.11`. The containers published no ports, had no host bind mounts, and ran with `--network none`. The fixtures use two synthetic principals, record references or foreign keys, one persisted job, and one waiting workflow.

| Check | SurrealDB | PostgreSQL |
|---|---|---|
| Fresh schema, CRUD and populated schema change | Passed. Compatibility level 4 required `MIGRATE EXISTING ROWS` for the non-optional field. | Passed with an explicit migration and existing rows. |
| Search, pagination, record permissions | Passed indexed full-text search, two record-user sign-ins, owner-filtered reads and denied cross-record updates. | Passed indexed text search and equivalent owner-policy checks with separate database roles. |
| Session deletion and atomic audit | Passed persisted session deletion, a rejected audit write rolling back the update, and successful commit of both. | Passed equivalent storage checks. |
| Four concurrent claims, recoverable lease, stale attempt | Passed one claim, subsequent reclaim, stale-settlement denial, terminal state change, and duplicate effect-ID rejection. | Passed equivalent checks. |
| Process restart, single workflow resume, logical recovery | Passed forced restart and single resume. HTTP export/import succeeded after excluding access definitions and recreating auth. Verified audit and restored record access. | Passed forced restart, single resume, and logical dump/restore into a fresh database on the same instance. |

The first SurrealDB restore attempt used WebSocket, which does not support export/import. A second attempt over HTTP failed because the full export contained a redacted access key. The passing procedure specifies `--accesses false` and recreates auth definitions separately. Backups contain application data, including synthetic password hashes in the fixture. Production restore procedures must account for protected backup storage, key recovery or rotation, and fresh authentication. The remote Rust SDK smoke also passed WebSocket connection, typed result decoding with a bound parameter, and cancellation of a multi-statement transaction. [Backups and recovery](https://surrealdb.com/docs/operate/self-hosted/backups-and-recovery)

Engine-level tests cover synthetic semantics. Application sessions, CSRF, protected HTTP admin, cross-tenant scoping through Mira, performance, power-loss durability, large migrations, cross-version upgrades, and independent disaster recovery remain unverified. The fixture checks rejecting a duplicate database record and a stale settlement. External-effect idempotency, bounded retries under contention, and worker cancellation require implementation-level verification.

## Reproduce and review

Start fresh disposable containers, let both report ready, and pass only those names to the fixture. It force-kills and restarts the named database containers. Use different containers for a rerun.

```sh
export M0_SURREAL_PASSWORD="$(openssl rand -hex 24)"
docker run -d --name mira-m0-surreal --network none --cap-drop ALL \
  --label org.mira.m0-fixture=surrealdb \
  --security-opt no-new-privileges -e SURREAL_TELEMETRY_PROVIDER=none \
  surrealdb/surrealdb@sha256:408eb8e5c9436670525e2bc2634b1e50ba74ce1b447eaf0094c35f73b67f9cb6 \
  start --user m0 --pass "$M0_SURREAL_PASSWORD" --bind 127.0.0.1:8000 \
  --deny-net --deny-scripting 'surrealkv:///tmp/mira-records?sync=every'
docker run -d --name mira-m0-postgres --network none --security-opt no-new-privileges \
  --label org.mira.m0-fixture=postgres \
  -e POSTGRES_USER=m0 -e POSTGRES_PASSWORD="$(openssl rand -hex 24)" -e POSTGRES_DB=m0 \
  postgres@sha256:266d3c257594e195b309ae9d1805e54c788f1d7b375f56bf6c367aac6c917e7b
uv run --project python --locked --no-dev python3 -B -m python.mira_tools.research.m0_record_checks surrealdb mira-m0-surreal
uv run --project python --locked --no-dev python3 -B -m python.mira_tools.research.m0_record_checks postgres mira-m0-postgres
```

The SurrealDB fixture uses the curl client only inside the database container's network namespace for synthetic record sign-in. See the [dependency inventory](dependency-inventory.md) for the toolchain, offline Cargo commands, outcomes, and limits.
