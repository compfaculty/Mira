# Current status

Updated 2026-12-19. **M5 is in progress.** The isolated Infinity consumer passed local recovery and admission tests. Production integration still needs dependency review, worker verification and owner approval. See the [backlog](backlog.md) for remaining work and the [risk register](../docs/research/risk-register.md) for exposure and mitigations.

- **Private self-hosting only.** [ADR 0004](../docs/adr/0004-baseline-selection.md#adoption-gates) records the approved Axum baseline, patched SurrealDB 4.0.1 Linux ARM64 digest, required restrictions and restore procedure. Artifact delivery, maintenance and ingress review remain open before deployment.
- **Open verification.** [Dependency reviews](#m1-supply-chain-checks), wider authorization policy, public ACME staging and [hosted restart tests](#m4-03-worker-settlement-and-restart-coverage) remain outstanding. Publication, licensing and API stability need separate decisions.
- **Evidence scope.** The results below describe prior checks on the indicated profiles. Full historical commands and results through this update are available with `git show cf2caf5:plans/status.md`.

## M1 HTTP baseline

The Rust 1.100.0 workspace passed formatting, Clippy and locked workspace tests in [CI at 9b48e43](https://github.com/compfaculty/Mira/actions/runs/47355209419). The reference app served loopback liveness. The [JSON patch](../docs/research/dependency-inventory.md#workspace-json-patch) passed local workspace and doc tests plus database, TOTP and ACME feature tests. That retest excluded live database and Pebble integrations.

### M1 supply-chain checks

On 2026-12-19 the [local supply-chain checks](../docs/research/supply-chain-review.md#local-verification-on-2026-12-19) used the [CI pins](../.github/workflows/supply-chain.yml). Hosted confirmation is pending.

- RustSec `5b2b7853b` reported 30 workspace warnings and 31 experiment warnings. The private deny policy passed. Release deny exited 4 for the ten unpublished Mira packages.
- Approved checksums passed and a modified import lock failed. Independent review matched 52 imported records. No blanket trust or exemptions were added.
- `cargo vet --locked` exited 255 with 355 missing deployment reviews. The [review plan](../docs/research/supply-chain-review.md#staged-review) covers 89 priority versions and 266 other versions. This gate still fails.

### Mira core coverage snapshot

At `9b48e43` two route tests covered 5 of 5 executable lines in `crates/mira/src/lib.rs` only. This historical measurement excludes the reference app and dependencies. Reproduce on ARM64 macOS with Rust 1.100.0, LLVM tools and cargo-llvm-cov 0.9.1 using `cargo llvm-cov -p mira --locked --offline -j 2 --json --summary-only`.

## M2 reference migrations and CRUD

The reference app passed migration, readiness and owner-scoped CRUD checks against the approved disposable database. The [items walkthrough](../docs/guides/items.md) covers setup and denials. The loopback profile trusts local services and the database runtime identity.

### M2 reference sessions and authorization

The HTTP suite paused uploads and revoked, replaced or expired the session. Revalidation after bounded body reads returned 401 and left rows unchanged. Unknown logins use a synthetic default-cost Argon2 check. Only a matching stored hash authorizes a session.

Migration 0009 passed fresh install, upgrade and replay checks. [Shared HTTPS password budgets](../docs/specs/web-foundations.md#https-login-rate-limits) survived app and database restarts. Concurrent attempts admitted five and denied the sixth. Missing budget state failed closed, and a denied bucket write rolled back the global update.

### M2 minimal app scaffold

The [CLI smoke test](../python/mira_tools/integration/cli/scaffold.py) verified loopback liveness and the generated route tutorial. The reference app and scaffold reject unsupported commands before HTTP startup.

### Standalone app and tutorial verification

A fresh scaffold exposed a yanked Serde pin. After the [dependency correction](../docs/research/dependency-inventory.md#standalone-app-resolution-on-2026-12-16), fresh lockfile resolution and the [first route](../docs/guides/first-route.md) passed locally.

### M2 supplied-certificate HTTPS

Local transport and startup denial tests covered certificate validation. Independent review led to stricter PEM parsing and a fix for listener shutdown after a connection task panic.

### M2 reverse-proxy HTTPS

Local checks covered trusted TCP peers, public origin, redirects and the generated TOTP admin flow behind a TLS proxy. The test proxy forwards security headers and Retry-After.

### M2 ACME HTTP-01

Local Pebble checks covered issuance, renewal, outage, expiry and recovery. Public DNS, ingress and Let's Encrypt staging remain unverified. Production issuance stays disabled.

### M2 ACME authentication

The reference and generated apps passed local enrollment, pending-session denial, second-factor login and administrator checks. The reference suite also covered concurrent redemption, single-use recovery, factor reset and session revocation.

The [hosted ARM64 job at 860a9d8](https://github.com/compfaculty/Mira/actions/runs/47551535710/job/145772980326) verified three fixture digests and passed HTTP-01 and TOTP using an expiring download URL. The replacement GitHub App download passed local checks. Registration, installation approval and a hosted rerun remain open.

### M2 graceful shutdown

The [shutdown suite](../python/mira_tools/integration/server/shutdown.py) passed locally for loopback, supplied certificates, reverse proxy and ACME. After a collision with an existing service on port 3000, the loopback fixture now uses a separate test port. All four modes passed SIGINT draining and SIGTERM deadline checks. Hosted confirmation is pending.

## M3-01 admin metadata registration

The [admin registry and service](../docs/specs/admin.md) validate model descriptors, field capabilities, action and record grants. Store operations apply tenant and row predicates.

### M3-02b admin HTML boundary

Server-rendered views passed checks for bounded input, session-bound CSRF, escaping and security headers. Edit forms require intersecting read and update scopes in one lookup. [UI decision](../docs/adr/0005-admin-ui-strategy.md)

### M3-02c mounted admin and SurrealDB audit

The reference and generated TOTP apps expose owner-scoped item CRUD after Host, Origin and administrator session checks. Migration 0010 adds the owner index and append-only audit. Live tests verified that an audit denial or constraint failure rolls back the item mutation.

## M4-01a job contract and worker

The [execution contract](../docs/specs/execution.md) tests cover competing claims, attempt fencing, retries, cancellation, authorized redrive and outbox deduplication using a controlled clock.

### M4-01b SurrealDB job store and restart

Live restart tests verified fenced recovery and atomic outbox and redrive audit writes. The adapter requires a trusted worker scoped to a dedicated database and a server clock that does not step backward. Revision checks and lease expiry guard commits.

### M4-02 durable workflows

Persisted cursors, job outcomes and named event receipts survived database restarts. Each activation and event acceptance uses a revision-guarded transaction. Producers can retry early events against the same wait position.

### M4-03 worker settlement and restart coverage

Paused-time regressions covered stalled settlement and delayed polling. Lease expiry wins deadline ties. After acknowledgement loss the store remains authoritative. Five simulated CI checks verified missing-test and failure detection. The server binary was unavailable for this revision. Both live and hosted restart checks remain pending.

## M5-01a isolated Infinity runtime

Three local runs reproduced duplicate input after partial state loss. [Infinity findings](../docs/research/infinity-report.md) document the pinned runtime, mock environment and recovery limits. The experiment has its own lockfile.

### M5-01b durable turns

The [live turn test](../crates/mira-execution/tests/surreal_restart/agent.rs) passed three consecutive runs with four database kills per run. It exercised schema replay, rollback, competing dispatch, scoped reservations and revoked grants.

### M5-01c durable Infinity checkpoint

Three [checkpoint runs](../docs/research/infinity-report.md#m5-01c-durable-infinity-checkpoint) passed with three hard database restarts each, covering admission, cancellation and receipt recovery.

### M5-01d provider budgets and approvals

Nine focused [policy tests](../docs/research/infinity-report.md#m5-01d-provider-budgets-and-approvals) passed with synthetic prices and usage. The in-memory probe cannot preserve spent approvals through restart.

### M5-02 durable policy

The [live policy test](../crates/mira-execution/tests/surreal_restart/policy.rs) passed four hard restarts. Competing workers, failed debit and refund writes, and replay after lost acknowledgements preserved balances and spent nonces.

### M5-02 typed tools and cancellation

[Runtime checks](../crates/mira-execution/tests/surreal_restart/runtime.rs) covered malformed receipts, strict decoding, stale versions, revoked grants, cancellation, supervisor loss, backpressure and timeout.

### M5-02 restored provider accounting

Restored requests initially spent zero durable calls. Four hard restarts verified [accounting and replay denial](../docs/research/infinity-report.md#m5-02-restored-provider-accounting) against the original scoped budget.

### M5-02 settled response recovery

The [recovery probe](../docs/research/infinity-report.md#m5-02-settled-response-recovery) rebuilt a missing checkpoint from trusted evidence across five hard restarts without another provider request.

### M5-02 provider reconciliation

[Independent final receipts](../docs/research/infinity-report.md#m5-02-provider-reconciliation) recovered a response lost before settlement. Calls without conclusive evidence remain blocked.

### M5-02 request admission

[Admission checks](../docs/research/infinity-report.md#m5-02-request-admission) reject injected history before reservation by comparing the complete ordered conversation and tool definitions.

### M5-02 first-use system prompt

[Prompt validation](../docs/research/infinity-report.md#m5-02-first-use-system-prompt) checks the pinned inbound digest and both thread IDs. [Trusted prompt tests](../docs/research/infinity-report.md#m5-02-trusted-provider-prompt) verify fixed outbound instructions, accounting and replay under `offline-double-v1`. Production prompt selection remains open.

### M5-02 bounded host inputs

The [host gate](../docs/research/infinity-report.md#m5-02-bounded-host-inputs) rejects concurrent submissions and permits two batches of up to two messages. The [step driver](../docs/research/infinity-report.md#m5-02-bounded-step-execution) rejects internal callbacks and retains one completion marker. Provider errors retire the handle. [Model resolutions](../docs/research/infinity-report.md#host-bound-model-admission) share one attempt per step. Resident-driver probes remain outside these limits.

On 2026-12-19 the isolated Linux ARM64 fixture passed 24 default tests, 33 durable tests and the separate live recovery test. Both profiles passed Clippy locally. The workspace passed 59 default and 77 expanded-profile tests. All six ignored fixtures ran separately through the shutdown and Pebble harnesses and four database restart tests.

### M5-03 dependency isolation

On 2026-12-19 all 15 checker tests and [seven non-AI graphs](../docs/04-security.md#non-ai-dependency-isolation) passed locally within the host profile scope. The full Python suite passed 63 tests.

At `8d6cfdc`, four jobs gated pinned uv setup on an undefined matrix value. A local YAML check flagged all four before the fix and passed after it. [CI](../.github/workflows/ci.yml) and [dependency isolation](../.github/workflows/non-ai-dependency-isolation.yml) now install uv unconditionally in those jobs. Only the supply-chain matrix uses the cargo-deny condition. Hosted verification and authorized agent controls remain open.

## Runnable examples

The [REST, session and bookstore examples](../examples/) passed local checks covering task CRUD and concurrency, authentication and revocation, simulated checkout and staff administration.

### Authentication cookbook

All five [walkthroughs](../examples/auth/) and live suites passed locally with synthetic identities and the approved ARM64 database fixture.

### Local example settings

Seven database tutorials built locally. Four launcher tests covered initialization, errors and credential isolation. Existing environments require manual password rotation. Preserve the old TOTP key until re-enrollment. [Setup and recovery](../examples/README.md#local-environment-files)

### Docker Compose examples

ARM64 Docker with Compose v5.8.1 passed REST, bookstore, auth and five cookbook startup checks. The external database binary is verified at startup. Other architectures and hosted verification remain open.
