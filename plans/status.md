# Current status

Updated 2026-12-18.

**M4 durable execution is implemented.** [Job recovery](#m4-01b-surrealdb-job-store-and-restart) and [workflow recovery](#m4-02-durable-workflows) passed earlier live tests. [M4-03](#m4-03-worker-settlement-and-restart-coverage) bounds settlement waits and adds a hosted restart check awaiting its first run.

**M5 is in progress.** [The local probe](#m5-01a-isolated-infinity-runtime) reproduced duplicate input after partial state loss. [M5-01b](#m5-01b-durable-turns) verified the storage boundary. [M5-01c](#m5-01c-durable-infinity-checkpoint) verified recovery with an actual Infinity checkpoint. [M5-01d](#m5-01d-provider-budgets-and-approvals) verified the local policy probe. [M5-02](#m5-02-durable-policy) verified the durable policy store locally. [Typed tools and cancellation](#m5-02-typed-tools-and-cancellation) and [restored provider accounting](#m5-02-restored-provider-accounting) passed isolated recovery checks. [Settled response recovery](#m5-02-settled-response-recovery) rebuilt a missing checkpoint without a provider request. [Provider reconciliation](#m5-02-provider-reconciliation) recovered a response lost before settlement. [Request admission](#m5-02-request-admission) now checks the full conversation and tool definitions in the isolated consumer. [First-use prompt validation](#m5-02-first-use-system-prompt) checks the pinned root-thread mock before dispatch. [Bounded host inputs](#m5-02-bounded-host-inputs) limit submissions through the isolated root handle. M1 supply-chain checks, wider M2 authorization policy and public ACME verification remain open.

- Project name and broad product direction: agreed.
- Baseline: owner approved clean Axum and the verified patched SurrealDB 4.0.1 Linux ARM64 build for private self-hosting. [ADR 0004](../docs/adr/0004-baseline-selection.md)
- Database: synthetic SurrealDB and PostgreSQL fixtures passed in M0, including stale-worker denial and restore. The remote SDK smoke passed. The retained SurrealDB artifact digest was confirmed on 2026-12-04. Artifact delivery and maintenance arrangements remain open before deployment. [Patched build](../docs/research/surrealdb-patched-build.md#optimized-release-verification)
- Infinity remains an experimental external dependency confined to a separate test workspace.
- Milestone M0: research delivered and baseline gate closed. See the [baseline report](../docs/research/baseline-report.md), [dependency inventory](../docs/research/dependency-inventory.md), [Infinity report](../docs/research/infinity-report.md), and [risk register](../docs/research/risk-register.md).
- Milestone M1: the Rust 1.100.0 workspace builds and the loopback reference app serves a static liveness endpoint. Package publication and API stability decisions remain open.
- Milestone M2: M2-01 delivered versioned migrations and loopback item CRUD in the opt-in SurrealDB reference app. [Verification](#m2-reference-migrations-and-crud)
- M2-02 added session authentication, owner-based CRUD authorization, a default-cost Argon2 fallback for unknown logins, and shared HTTPS password budgets for sign-in, enrollment, and factor reset. [Verification](#https-login-rate-limiting)
- M2-03 delivered an offline-capable CLI scaffold for a minimal loopback app. [Verification](#m2-minimal-app-scaffold)
- M2-04 added supplied-certificate HTTPS to the scaffold and default reference app. [Verification](#m2-supplied-certificate-https)
- M2-04 added an opt-in Let's Encrypt staging profile with locally verified HTTP-01 and renewal. [Verification](#m2-acme-http-01)
- M2-04 added reverse-proxy HTTPS with a configured public origin and exact TCP-peer trust. [Verification](#m2-reverse-proxy-https)
- M2-05 added QR-based authenticator enrollment and TOTP confirmation to the loopback reference app. [Verification](#m2-authenticator-enrollment)
- M2-05 requires an authenticator code at sign-in for enrolled users in the loopback reference app. [Verification](#m2-authenticator-sign-in)
- M2-05 issues single-use recovery codes at authenticator enrollment and accepts them during pending sign-in. [Verification](#m2-recovery-codes)
- M2-05 resets the authenticator factor after fresh password and second-factor verification. [Verification](#m2-factor-reset)
- M2-05 requires current admin membership and completed second-factor sign-in on the loopback admin route. [Verification](#m2-admin-policy)
- M2-05 includes the same default admin guard and first-admin enrollment flow in the CLI scaffold's loopback TOTP profile. [Verification](#m2-scaffold-authentication)
- M2-05 serves the generated TOTP admin flow over supplied-certificate HTTPS with Secure, transport-specific cookies. [Verification](#m2-https-authentication)
- M2-05 serves the generated TOTP admin flow through a trusted TLS-terminating reverse proxy. [Verification](#m2-reverse-proxy-authentication)
- M2-05 serves the generated TOTP admin flow over ACME HTTPS with Secure cookies and an HTTP listener dedicated to challenges and redirects. [Verification](#m2-acme-authentication)
- M2-06 adds bounded signal-driven shutdown for the reference and generated apps in all four server modes. [Verification](#m2-graceful-shutdown)
- M3-02b implements the server-rendered admin boundary under approved ADR 0005. M3-02c wires the boundary into the TOTP reference and generated apps. [Verification](#m3-02c-mounted-admin-and-surrealdb-audit)
- Initial target: private self-hosting. Mira's own license and external distribution review are deferred. Applicable upstream terms and notices still apply. See [governance](../docs/07-governance.md).

## Docker Compose examples

EX-06 verified on ARM64 Docker with Compose v5.8.1. The pinned Rust image built the REST and database targets with locked fetch and network-disabled compilation. Local Compose runs passed REST task listing, the seeded Folio catalog and reader login, standalone auth readiness and all five cookbook clients. The JWT shortcut also passed registration, login, refresh and replay denial using a Git-ignored local binary path. Demo containers and networks were removed. The database executable is verified at startup and stays outside the image. Independent static review found no blocking issues. Other host architectures and hosted CI remain unverified.

## Local example settings

EX-05 adds [per-tutorial settings](../examples/README.md#local-environment-files) and a Python launcher for seven database-backed tutorials. All seven locked Cargo builds resolved locally. `python3 -B examples/tests/test_env.py` passed four tests covering templates, initialization, error handling and credential isolation. Git ignore rules and tutorial links passed local checks. Independent review found no blockers. Live HTTP checks used the separate disposable fixture runner.

The bookstore environment template regression is fixed: password assignments remain empty and initialization generates a distinct 32-byte TOTP key per independent environment. `python3 -B examples/tests/test_env.py` passes four tests, including required empty password fields, and `git diff --check` passes. Previously initialized environments are documented to rotate exposed passwords while preserving an old TOTP key until encrypted authenticator secrets can be re-enrolled; the launcher does not overwrite existing `.env` files or rotate keys automatically.

## Authentication cookbook

EX-04 adds [five loopback applications](../examples/auth/) in one unpublished Cargo package. The lockfile adds only that package. The shared reference login checks the password and writes the session in one transaction. Password reset expires the same record, including when no prior session exists.

- Local verification used Rust 1.100.0 and the digest-checked ADR 0004 ARM64 fixture on loopback. All five Python walkthroughs and live suites passed. Cases include cross-object role changes, refresh races and replay, expired proofs and concurrent password reset, pending MFA sessions, single-use recovery codes, key rotation and owner isolation.
- Workspace formatting, locked offline Clippy with warnings denied, workspace tests and the doc-test command passed. The combined SurrealDB and reference TOTP profiles passed Clippy and tests. Existing auth and bookstore HTTP suites and CLI scaffold validation passed. The hosted CI job has not run locally. Cargo audit, deny and vet were unavailable.
- Independent review prompted changes to bind MFA authorization to the submitted cookie, paginate key metadata, clean up failed deliveries and prevent old-password session issuance after reset. Follow-up review found no remaining blockers. [Limits](../docs/research/risk-register.md#authentication-cookbook)

## Runnable examples

On 2026-12-18 the [three example guides](../examples/) passed local checks on Rust 1.100.0. The lockfile adds four unpublished workspace packages and no external packages or version changes. Auth and Folio reuse the reference session sources. Explicit router selection keeps the standalone auth service password-only when Cargo unifies features with the bookstore. The reference and generated TOTP profiles still require their enrollment key.

- EX-01 and EX-02 passed their documented curl sequences against fresh processes. REST router tests exercised pagination, invalid input, CRUD and concurrent partial updates.
- EX-02 and EX-03 passed [live HTTP checks](../examples/tests/live.py) with combined and separate builds. Local macOS apps used a disposable loopback Docker fixture with the verified patched ARM64 binary from ADR 0004, published on port 8800. The suite covered migration replay, denied runtime privilege creation, duplicate registration, session expiry and logout, two-factor admin access, CSRF, audited writes, stock contention, price tampering, checkout replay, payment history and revocation during a cart upload.
- Chrome via Playwright exercised sign-in, adding a book, simulated decline and approval, and category creation with a completed staff session. [Screenshots](../examples/bookstore/README.md) use fictional records. Independent review identified shared seed credentials, delayed session checks, stale stock edits, form Origin handling and Cargo feature unification. The follow-up review found no remaining blockers. [Residual risks](../docs/research/risk-register.md#example-applications)
- Local checks passed with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`, `cargo test --workspace --locked --offline` (59 passed, one pre-existing ignored shutdown fixture), and `cargo test --workspace --doc --locked --offline` (no doctests). Clippy and tests also passed for the example and reference database profiles, including TOTP. The shared password profile passed 11 tests and the combined database profile passed 31. The REST no-default profile passed two tests.
- `python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira` passed after allowing loopback access. The hosted Linux fixture job has not run for these changes. `cargo audit`, `cargo deny check` and `cargo vet` were unavailable locally.

## M1 HTTP baseline

Local checks used Rust 1.100.0 from the installed stable toolchain on ARM64 macOS and a scratch cache copied from M0. Each command exited 0.

```sh
cargo fmt --all -- --check
cargo build --locked --offline -j 2 -p mira-reference-app
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo metadata --offline --locked --filter-platform aarch64-apple-darwin --format-version 1
cargo tree --locked --offline -p mira-reference-app -e normal,build
```

Both route tests passed. The built app returned `200 ok` for `GET /healthz`, 405 for `POST /healthz`, and 404 for `GET /missing` over loopback. This checks liveness only. The build and tests reported macOS SDK and linker warnings about locating the system temporary directory. The doc-test command found zero doctests. Unfiltered offline metadata required an uncached WASI archive and was retried with the host platform filter.

## M1 baseline CI

The [GitHub Actions workflow](../.github/workflows/ci.yml) includes an Ubuntu 24.04 baseline job on pull requests and pushes to `main`. That job installs the workspace-pinned toolchain, checks formatting, runs Clippy with warnings denied, and runs locked workspace tests. Checkout is pinned by commit, requests read-only access, and disables credential persistence. Independent static review found no blocking issues. [Checkout revision](https://github.com/actions/checkout/commit/3d3c42e5aac5ba805825da76410c181273ba90b1)

The workflow YAML parsed and its triggers, permissions, checkout settings, and commands matched the intended configuration. The exact workflow commands exited 0 locally with Rust 1.100.0 on ARM64 macOS and a preinstalled compiler and offline Cargo cache. Both route tests passed. GitHub CI run #1 passed on `main` at `9b48e43`, including formatting, Clippy, and locked workspace tests on Ubuntu. [CI run #1](https://github.com/compfaculty/Mira/actions/runs/47355209419)

The dedicated shutdown job runs `python3 -B crates/mira/tests/shutdown.py` after a locked fetch. All four modes drained on SIGINT and enforced the deadline on SIGTERM in the offline Linux ARM64 retest. Hosted verification of this job is pending.

### M1 supply-chain checks

On 2026-12-18 the [workflow](../.github/workflows/supply-chain.yml) was split into independent jobs using Rust 1.100.0. Local reproduction confirmed that cargo-audit 0.22.0 rejected `--locked` and cargo-deny 0.18.3 rejected `check --all`. The older deny parser also rejected CVSS 4.0 in the current advisory database. The [revised commands](../docs/04-security.md#reproducible-supply-chain-checks) ran in network-disabled Linux ARM64 containers with pre-fetched inputs. Hosted execution is pending.

- `cargo audit --file Cargo.lock --db /review/latest --no-fetch` with RustSec `d1dd20e` (2026-12-18, 1,662 advisories) passed with 30 warnings after the [serde_json patch](../docs/research/dependency-inventory.md#workspace-json-patch). Review the remaining warnings before release.
- The owner approved private workspace checks, two exact CDLA exceptions, selected deployment audits from Google and Mozilla, and staged reviews on 2026-12-18. [Scope and supporting evidence](../docs/research/supply-chain-review.md)
- `python3 -B scripts/private_deny.py --offline` (cargo-deny 0.22.2) passed advisories, bans, licenses and sources. `cargo deny --locked --offline check all` exited 4 for the ten unpublished Mira packages only. Release licensing remains deferred. Five private-policy tests passed. A temporary unapproved trust-root version failed as expected. A scratch Docker build verified the notice copy, without rebuilding the full demo images.
- `sha256sum -c supply-chain/approved.sha256` passed and detected a modified import lock in a disposable copy. `cargo vet --locked` (0.10.2) exited 255 with 355 missing deployment reviews, down from 378. Independent review matched 52 selected full and delta records to the pinned sources. No exemptions or blanket trust grants were added.
- The [first pass](../docs/research/supply-chain-review.md#staged-review) checked archive integrity and selected execution paths for eight packages. Complete the 89 uncovered priority versions and 266 other transitive versions. Vet remains a failing CI gate until coverage is complete.

The preceding JSON patch on Rust 1.100.0 passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked --offline -j 4 -- -D warnings`, `cargo test --workspace --locked -j 4` and `cargo test --workspace --doc --locked`. With Cargo offline, `cargo test -p mira-auth-cookbook -p mira-example-bookstore -p mira-example-auth -p mira-reference-app --features surrealdb,mira-reference-app/totp --locked -j 4` and `cargo test -p mira --features acme --locked -j 4` also passed. Live database and Pebble integrations were outside this retest.

### Mira core coverage snapshot

The two route tests covered 5 of 5 executable lines in `crates/mira/src/lib.rs` at commit `9b48e43`. The 100% figure covers this library alone. The reference app binary and dependencies fall outside the measurement.

The measurement used Rust 1.100.0, its LLVM coverage tools, and `cargo-llvm-cov` 0.9.1 on ARM64 macOS. The command assumes cached dependencies.

```sh
cargo llvm-cov -p mira --locked --offline -j 2 --json --summary-only
```

## M2 SurrealDB reference profile

The initial opt-in `surrealdb` profile added `GET /readyz` to the loopback reference app. It read the seeded readiness record over WebSocket with a database-scoped Viewer account. The app received the Viewer password through its environment and bounded connection setup and readiness waits. An operator applied `0001_readiness.surql` separately.

The retained binary matched the approved SHA-256 and reported `4.0.1 for linux on aarch64`. In a disposable, network-disabled Linux ARM64 container with SurrealKV and the required capability denials, the versioned migration applied twice, the Viewer read the record, an invalid password failed, and the Viewer could not change the stored value. The read returned an empty result after an operator deleted the record. Reapplying the migration and restarting SurrealDB preserved the seeded value.

`cargo tree --offline --locked -p mira-reference-app --features surrealdb --target aarch64-unknown-linux-gnu -e normal,build` resolved the remote SDK at 4.0.1 and `url` at 2.5.9. The active graph excluded the embedded engine. The checked lock adds no package versions outside the union of the M1 workspace lock and reviewed M0 SDK lock.

The default profile passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings`, and `cargo test --workspace --locked --offline -j 2`. Both HTTP route tests passed. Independent static review found no blocking issues after the app switched to sharing a single authenticated SDK session and bounded the SDK request channel.

One SDK-enabled build passed in a network-disabled Linux ARM64 container using pinned Rust 1.100.0 and `cargo test --workspace --locked --offline --features mira-reference-app/surrealdb --no-run -j 2`. The built test executable ran `database::tests::readiness_fails_closed_when_database_is_unavailable` and passed. With the digest-verified patched server, the built app rejected an invalid Viewer password at startup. The loopback HTTP smoke observed `200 ready` with the seeded record, `503 database unavailable` after deletion, and `200 ready` after restoration. `/healthz` returned `200 ok` before and during the readiness failure.

Broad supply-chain checks were skipped.

## M2 reference migrations and CRUD

The reference app runs an explicit `migrate` command with a database Owner credential. Each ordered migration and its version record commit together. The serving process uses a separate record credential scoped to the readiness read and item CRUD. The item routes accept bounded JSON on the literal loopback origin. [Setup and API](../README.md#surrealdb-reference-profile)

The digest-verified patched SurrealDB 4.0.1 server ran in a disposable, network-disabled Linux ARM64 fixture. Tests covered fresh setup, upgrade from a manually applied 0001, rollback on an intentional 0002 schema conflict, successful retry, and replay that preserved probe state. HTTP checks covered create, read, update, delete, missing records, invalid titles, oversized bodies, and readiness. Invalid runtime credentials were rejected. The runtime identity could neither read the service password hash or migration ledger nor change readiness or issue DDL.

The SDK-enabled test binaries were built offline using Rust 1.100.0 and `cargo test --workspace --locked --offline --features mira-reference-app/surrealdb --no-run -j 2`. Four route and validation tests passed. The default profile passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings`, and `cargo test --workspace --locked --offline -j 2`. Independent static review found no blocking issues. The only new locked package was Axum's JSON error-path helper, `serde_path_to_error 0.1.20`, whose cached archive matched the lockfile checksum. Broad supply-chain audits were skipped.

## M2 reference sessions and authorization

Migration 0003 adds operator-provisioned users, one active session per user, and item ownership. SurrealDB verifies Argon2 password hashes and persists SHA-256 digests of opaque session tokens. The app checks expiry and ownership, requires the literal loopback origin for mutations, and returns 404 for absent, ownerless, or other users' items. Legacy rows remain stored for operator assignment. [Setup and test command](../README.md#reference-app-sign-in)

The approved, digest-verified patched SurrealDB 4.0.1 server ran in disposable, network-disabled Linux ARM64 containers. Fresh and upgraded databases passed five SDK-enabled Rust tests and the two-user HTTP denial-path test. HTTP verification denied missing and malformed cookies, invalid passwords, missing and foreign origins, cross-user reads and writes, superseded cookies, and logged-out or expired sessions. It also verified the stored digest, legacy row preservation, and session survival across a server and app restart.

The SDK-enabled binaries built with Rust 1.100.0 and `cargo test --workspace --locked --offline --features mira-reference-app/surrealdb --no-run -j 2`. Formatting, default-profile Clippy and workspace tests, and `git diff --check` passed. Independent static review found no blocking issue for the loopback profile. The lockfile adds direct references to already locked versions of `hex`, `rand`, and `sha2`. Broad supply-chain audits were skipped.

Create, update, and delete now parse the bounded request body before revalidating the session cookie. The delete handler consumes its bounded body before authorization so a client cannot hold the request open during upload and retain an earlier authorization decision. Owner-scoped writes and the existing TOTP-aware session predicate remain in use. The disposable HTTP regression pauses uploads, revokes, replaces, or expires Alice's session, then confirms 401 and unchanged item rows. Against the original item handlers, this regression failed at the expected 401 assertion; with the fix, the suite passed valid CRUD, owner isolation, TOTP, and all denial paths. The approved patched SurrealDB 4.0.1 ran in a disposable network-disabled Linux ARM64 container with Rust 1.100.0. `cargo fmt --all -- --check`, `cargo check -p mira-reference-app --features surrealdb,totp --locked --offline`, `git diff --check`, and generated scaffold validation passed. The loopback profile still trusts local services and the database runtime identity; wider authorization policy remains open under M2-02.

### Password sign-in timing

The shared session module uses SurrealDB's pinned default Argon2 cost for a synthetic fallback hash. Only a matching stored hash can authorize a session. Independent review confirmed that the typed hash guard prevents a public fallback match from authorizing a missing account or an existing record without a password hash. No schema or dependency changes were required.

The digest-verified patched SurrealDB 4.0.1 ran in a disposable Linux ARM64 container with loopback only, using Rust 1.100.0 for the reference app. In seven alternating HTTP denial attempts per account type, spaced above the throttle interval, median latency was 31.9 ms for a known user and 5.5 ms for an unknown user before the change. After the change the medians were 33.9 ms and 34.6 ms. This measures one fixture with default-cost hashes. The test suite uses response assertions without timing thresholds.

The fixture verified that the synthetic password matches its fallback hash, then denied that password for both an absent username and a real fixture account whose hash was missing. Both returned 401 without a session cookie. `python3 -B examples/reference-app/tests/session_http.py` passed over loopback HTTP and supplied-certificate HTTPS. `python3 -B examples/reference-app/tests/admin_http.py` exercised the existing TOTP admin flow over supplied-certificate HTTPS.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-reference-app --features surrealdb --locked --offline -j 2
cargo test --workspace --features mira-reference-app/totp,mira-reference-app/acme --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo build --locked --offline -p mira-reference-app --features totp -j 2
git diff --check
```

These commands passed. The doc-test command found zero doctests. Cargo audit, deny, and vet were unavailable locally. Hosted CI was outside this run.

### HTTPS login rate limiting

Migration `0009_login_rate_limit` adds persistent global and username-bucket budgets. HTTPS sign-in reserves from both atomically before verifying a password. The upgrade fixture exercised a database migrated through 0008, then applied 0009 and replayed the migration command. The pinned database retained the budget rows after a restart. There were no new dependencies or lockfile changes. [Limits and deployment scope](../docs/specs/web-foundations.md#https-login-rate-limits)

The fixture used the digest-verified patched SurrealDB 4.0.1 and Rust 1.100.0 in a network-disabled Linux ARM64 container. Six simultaneous attempts for one username across two reference app instances produced five password denials and one non-cacheable `429` with `Retry-After: 12`. The prior binary admitted two attempts and returned four process-local denials. The updated binary retained the limit after both processes exited, admitted a different username, and refilled the exhausted bucket. A newly generated app on a separate database passed the same checks. Seeding an exhausted global budget denied a fresh username. Missing migration and denied bucket creation both returned `503` without a session cookie. Denied creation left the global timestamp unchanged. Independent static review found no blocking issues after the runtime correction to the transaction's result index.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-reference-app --features surrealdb --locked --offline -j 2
cargo test --workspace --features mira-reference-app/totp,mira-reference-app/acme --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo build --locked --offline -p mira-reference-app -p mira-cli --features mira-reference-app/totp -j 2
python3 -B examples/reference-app/tests/login_rate_limit.py /path/to/app-binary
python3 -B examples/reference-app/tests/session_http.py
python3 -B examples/reference-app/tests/admin_http.py
python3 -B crates/mira/tests/proxy.py /path/to/app-binary --auth
python3 -B crates/mira/tests/acme_pebble_auth.py /path/to/pebble /path/to/pebble-challtestsrv /path/to/surreal
git diff --check
```

The generated app resolved its lockfile with `cargo generate-lockfile --offline` and built with `cargo build --locked --offline --features totp -j 2`. The live rate-limit regression used supplied-certificate HTTPS. The existing session and ownership checks passed on loopback and supplied-certificate HTTPS. The admin flow passed over supplied-certificate HTTPS, a trusted TLS-terminating proxy, and a live certificate issued by digest-verified Pebble v2.10.3 to a generated app. The ACME/TOTP workspace profile passed local Clippy and tests. Hosted CI and public staging were outside this verification. Cargo audit, deny, and vet were unavailable locally.

#### Shared HTTPS password budgets for enrollment and reset

The regression failed against the prior binary when Alice's first reset password check received a process-local 429 immediately after enrollment. With the update, Alice used five admissions across sign-in, enrollment, and invalid reset passwords. Further password checks on all three routes returned 429 with `Retry-After: 12`, `Cache-Control: no-store`, and no session cookie. Bob and an unknown username received independent admissions. The denied reset left the pending session and recovery code usable. The same regression passed in a newly generated TOTP app.

The digest-verified patched SurrealDB 4.0.1 ran in a network-disabled Linux ARM64 container. Migration 0009 applied to a fresh database and upgraded a database with migrations 0001 through 0008. Replaying migration preserved the existing global timestamp. The database reported select, create, and update permissions scoped to `mira_service:reference` and `FOR delete NONE`. Missing migration and denied bucket creation yielded non-cacheable 503 responses with no new session. Failed bucket creation rolled back the global update. Removing the global record with active sessions also yielded 503 on enrollment and reset without changing factor state. The concurrent sign-in regression admitted five attempts and denied the sixth, then checked that the limit persisted across app restarts and refilled. Persisted rows survived a separate database restart.

The session, TOTP, and admin HTTP suites passed over supplied-certificate HTTPS on fresh and upgraded databases and over loopback HTTP on a fresh database. Independent static review found no blocking issues in session identity, reservation retries, or migration permissions. The Rust tests exercised stable bucket selection, response format, an uninitialized SDK client, typed transaction conflict retry and exhaustion, and unexpected errors.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-reference-app --features surrealdb --locked --offline -j 2
cargo test --workspace --features mira-reference-app/totp,mira-reference-app/acme --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo build --locked --offline -p mira-cli -p mira-reference-app --features totp -j 2
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
git diff --check
```

The scaffold smoke passed with loopback socket access after the default sandbox denied the health check. The doc-test command found zero doctests. The workspace's manually invoked shutdown and Pebble fixtures remained ignored in the Rust test commands. Cargo audit, deny, and vet were unavailable locally. The workspace manifests and lockfile did not change.

## Standalone app and tutorial verification

On 2026-12-16 the default reference binary processed HTTP configuration when asked to migrate. A regression test reproduced the wrong error with an invalid HTTP mode. The reference app and scaffold now reject unsupported commands before server startup. A separate clean scaffold failed to resolve yanked Serde 1.0.229. [Dependency evidence](../docs/research/dependency-inventory.md#standalone-app-resolution-on-2026-12-16)

The [getting-started guide](../START_HERE.md) includes a [route tutorial](../docs/guides/first-route.md) embedded in generated READMEs. The scaffold smoke test resolved a fresh lock offline, checked the default server on loopback, applied the documented edits and ran seven HTTP cases in the generated project. CI now includes this check. Hosted results are pending.

Local checks on ARM64 macOS with Rust 1.100.0 passed.

```sh
cargo test --offline --locked -p mira-reference-app --test commands
cargo build --locked --offline -p mira-cli
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo test --workspace --doc --locked --offline
cargo test --locked --offline -p mira-reference-app --features surrealdb
cargo test --offline --locked -p mira-reference-app --features totp
cargo test --locked --offline -p mira-reference-app --features totp,acme
```

The workspace ran 57 tests with one shutdown fixture ignored by Cargo. Running `python3 -B crates/mira/tests/shutdown.py` separately verified graceful drain and forced closure in all four server modes. The doc-test command selected zero tests. The three feature runs passed 11, 16 and 16 tests respectively. All three [job exercises](../docs/guides/jobs.md) passed individually. The item client passed a Python syntax check. Live database and authenticator flows were outside this run. Cargo audit, deny and vet were unavailable.

The shutdown regression suite now runs in its own Ubuntu CI job with a 10-minute job limit. CI fetches the locked Cargo dependencies before the suite builds its ignored fixture offline. The suite covers loopback HTTP, supplied-certificate HTTPS, trusted reverse proxy, and ACME using locally generated certificates and a disposable local state directory; it checks SIGINT draining and SIGTERM deadline enforcement for stalled requests. Child fixtures are killed on teardown. No production certificate, public ACME endpoint, or secret is required. Hosted execution is pending.

## M2 minimal app scaffold

`mira new` creates a standalone Cargo project with the pinned toolchain, a local Mira crate dependency, and loopback liveness. The CLI rejects invalid names and existing destinations and escapes the dependency path in the generated manifest. The CLI has no external dependencies. The full application scaffold depends on the HTTPS and authentication milestones. [Quickstart](../README.md#scaffold-a-minimal-app)

These checks passed on ARM64 macOS with Rust 1.100.0.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo build --locked --offline -j 2 -p mira-cli
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
```

The smoke test rejected invalid names, a missing dependency path, and an existing symlink. It preserved edits to a generated manifest and left the parent Cargo workspace unchanged. The generated app resolved its lockfile from the local cache, built offline, and returned HTTP 200 with the body `ok` from `GET /healthz`. The HTTP check required permission for loopback networking. Broad supply-chain audits were outside this check.

## M2 supplied-certificate HTTPS

The generated app and the default reference app load and validate the PEM chain, trust root, validity dates, server name, and private key before opening a listener. TLS is required on the HTTPS socket. The SurrealDB reference profile rejects HTTPS before initializing the database because its sessions and origin checks are specific to loopback HTTP. [Operator setup](../README.md#serve-https-with-your-certificates)

Rust 1.100.0 on ARM64 macOS passed these checks.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo build --locked --offline -j 2 -p mira-reference-app -p mira-cli
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
python3 -B crates/mira/tests/https.py target/debug/mira-reference-app
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
git diff --check
```

The same HTTPS suite ran against the generated app after an independent offline lockfile resolution and build. Both binaries rejected 24 configurations before binding, including malformed PEM, mixed certificate and key blocks, mismatched keys, untrusted or incomplete chains, out-of-date certificates, and wrong names. A trusted private root and intermediate produced HTTP 200 with body `ok` over TLS. The suite also checked plaintext rejection, concurrent handshakes, and timeout of an unfinished handshake. A separate invocation of the `surrealdb` binary rejected a valid TLS configuration without starting the database connection. A live database was outside this test.

Independent review identified permissive PEM parsing and listener shutdown on a connection-task panic. The implementation now checks PEM envelopes before decoding and reaps failed connection tasks without stopping the listener. The reviewer retested the PEM rejection paths and reported no remaining blocking findings. The lockfile adds dependency edges to existing versions only. Cached archives for the HTTP, TLS, native crypto, roots, and zeroization packages matched the lockfile checksums. The default build now activates the AWS-LC native build. Cargo audit, deny, and vet were unavailable in the local toolchain. ACME issuance and renewal and reverse-proxy forwarding remain open.

## M2 ACME HTTP-01

The opt-in `acme` feature supports Let's Encrypt staging for a single Unix host and one DNS hostname. The account and verified certificate/key pair use separate atomic records with mode `0600` in an exclusively locked directory with mode `0700`. The ACME HTTPS client restricts requests to the configured directory authority. Public staging with an operator-owned hostname is pending and gates production enablement. [Operator setup](../README.md#try-automatic-certificates-with-lets-encrypt-staging)

The ARM64 macOS fixture used pinned Rust 1.100.0 and the digest-verified Pebble v2.10.3 and DNS test binaries from the upstream release. It performed real HTTP-01 through loopback for a synthetic hostname. The test verified challenge-only HTTP before issuance, an origin-pinned redirect, cached reuse after restart, live renewal with an unchanged account, and service with the existing valid certificate during CA failure. At expiry, a client without certificate verification could not complete a TLS handshake, an established keep-alive connection closed, and HTTP redirects stopped. A later retry installed a verified certificate and restored HTTPS. [Fixture release](https://github.com/letsencrypt/pebble/releases/tag/v2.10.3)

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --locked --offline --features mira-reference-app/acme -j 2
cargo test --locked --offline -p mira-reference-app --features acme,surrealdb -j 2
python3 -B crates/mira/tests/acme.py /path/to/pebble /path/to/pebble-challtestsrv
python3 -B crates/mira/tests/https.py target/debug/mira-reference-app
```

A freshly generated app resolved and checked the ACME feature offline. The supplied-certificate suite passed all 24 startup denial cases and its TLS transport checks.

Independent review found a watch-lock deadlock on expiry and an unintended trust-root downgrade during initial dependency resolution. Expiry now drops the read guard before updating the certificate state, and the lockfile preserves every pre-existing version. The review verified archive hashes for the 23 added package versions. The ACME feature pins `instant-acme 0.8.5` (Apache-2.0) for protocol and account handling and `x509-parser 0.18.1` (MIT or Apache-2.0) for certificate validity dates. Automatic full advisory, license-policy, and vet checks remain open. [Client release](https://github.com/djc/instant-acme/releases/tag/0.8.5)

## M2 reverse-proxy HTTPS

Proxy mode admits HTTPS metadata from explicitly listed TCP peers. The router receives the configured public URI and Host with forwarding headers stripped. Other requests with a path get an origin-pinned 308. The SurrealDB reference binary rejected proxy mode before database initialization because its sessions require loopback development HTTP. [Operator setup](../README.md#serve-behind-a-reverse-proxy)

The local TLS-terminating proxy returned `200 ok` over verified HTTPS and forwarded an HTTP request that received a 308 to the configured origin. Direct requests from an unlisted TCP peer received the same redirect with and without spoofed forwarding metadata, including when the spoofed scheme and host matched the public origin. The fixture also covered ambiguous or invalid forwarding values, absolute request targets, preserved query strings, and invalid startup configuration. Independent review found no blocking issue and reran the Rust tests and six loopback checks.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --locked --offline --features mira-reference-app/acme -j 2
cargo test --locked --offline -p mira-reference-app --features acme,surrealdb -j 2
python3 -B crates/mira/tests/proxy.py target/debug/mira-reference-app
python3 -B crates/mira/tests/https.py target/debug/mira-reference-app
git diff --check
```

The generated app built offline and passed the same proxy fixture as the reference app. The supplied-certificate suite passed all 24 startup-denial cases. The proxy layer uses the existing Axum package with the `original-uri` feature enabled. The dependency lock is unchanged. Live database and public ACME staging were outside this verification.

## M2 authenticator enrollment

Migration 0004 adds encrypted enrollment state for the reference app's opt-in `totp` feature. Starting enrollment requires a live session and the user's password. Confirmation reserves one of five attempts against the current setup, verifies the code, and atomically marks the factor verified with its accepted time step. The QR response is generated locally and marked `no-store`. [Enrollment setup](../README.md#enroll-an-authenticator-app)

Fresh and 0003-upgraded databases passed the HTTP enrollment suite using the approved, digest-verified patched SurrealDB 4.0.1 binary in network-disabled Linux ARM64 containers. Tests rejected missing or superseded sessions, wrong passwords, foreign origins, cross-user confirmations, superseded setups, invalid codes, replay, and a sixth attempt. Exactly one of two concurrent valid confirmations activated the factor. An independent QR reader decoded the SVG and a separate TOTP implementation computed a successful confirmation from the scanned payload. A database fixture simulating an expired enrollment rejected confirmation with an otherwise valid code. The database stored ciphertext and the verification time step.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features totp
python3 -B examples/reference-app/tests/totp_http.py
git diff --check
```

Independent review found a protected SurrealQL binding and verified the transaction's response indexing. Both were corrected before the HTTP checks passed. The reviewer verified lockfile checksums for all 14 new registry archives and confirmed that existing package versions were retained. TOTP uses `totp-rs 6.0.0`, QR rendering uses `qrcode 0.14.1` with only SVG enabled, and encryption uses the existing AWS-LC AES-256-GCM implementation. Full advisory and license-policy checks remain open.

## M2 authenticator sign-in

Migration 0005 extends the existing session record with its enrollment binding and pending attempt count. A verified password issues a five-minute pending cookie for an enrolled user. Protected routes reject that cookie and any password-only cookie issued before enrollment. A valid code advances the factor's last accepted step and rotates the pending cookie into a 30-minute authenticated session in one database transaction. [Sign-in setup](../README.md#sign-in-with-an-authenticator-app)

The HTTP regression failed against the preceding enrollment-only build and passed against the new build with the digest-verified SurrealDB 4.0.1 server in a network-disabled Linux ARM64 container. It covered denial on all item routes, cookie rotation, enrollment-code replay, concurrent sign-in verification, replay in a new challenge, attempt exhaustion, and logout. A separate fixture rejected a replay after restarting the app and database, and rejected an expired pending cookie. Independent review caught an incorrect SurrealQL projection and verified the corrected queries, including concurrent completion and restart persistence.

Fresh and 0004-upgraded databases applied migration 0005 and skipped it on a second migration run. The upgrade preserved an unenrolled user's existing session, denied an enrolled user's existing password-only cookie in both feature profiles, and denied new password-only sign-ins for the enrolled user in the `surrealdb`-only build.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features totp
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features surrealdb
python3 -B examples/reference-app/tests/session_http.py
python3 -B examples/reference-app/tests/totp_http.py
git diff --check
```

Dependency manifests and the lockfile are unchanged. Broad dependency audits were outside this slice. The combined Rust suite left its existing Pebble integration fixture ignored. Recovery, factor reset, admin policy, scaffold integration, and account-level throttling remain open.

## M2 recovery codes

Migration 0006 adds an optional list of recovery code hashes to the factor and a create-only recovery audit table for the runtime identity. Successful enrollment confirmation returns 200 and displays eight randomly generated 128-bit codes in a non-cacheable response. `POST /login/recovery` requires the password-verified pending cookie and shares its five-attempt budget with TOTP. Removing the matching hash, rotating the cookie, and recording the audit event commit in one transaction. Preexisting enrollments retain TOTP sign-in and have no recovery codes. [Recovery setup](../README.md#sign-in-with-an-authenticator-app)

The HTTP regression failed against the preceding build and passed with the digest-verified SurrealDB 4.0.1 server in network-disabled Linux ARM64 containers. Fresh and 0005-upgraded databases applied migration 0006 and skipped it on rerun. Tests verified that activation returned one set once, password verification was required, another account's code was denied, exactly one concurrent redemption completed, and a fresh challenge rejected the spent code. A database restart preserved that denial and left another unused code redeemable. A storage fixture independently matched the remaining digests to the issued codes and confirmed that successful redemptions produced owner-and-time audit records.

Independent review found and corrected a fixed-length array constraint. The corrected schema passed runtime-identity SQL verification, including rollback of code removal and rotation when an audit write raised an error. Audit insertion depends on retaining the migration's create permission. An owner override can suppress insertion without a write error.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features totp
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features surrealdb
python3 -B examples/reference-app/tests/session_http.py
python3 -B examples/reference-app/tests/totp_http.py
git diff --check
```

Dependency manifests and the lockfile are unchanged. Broad dependency audits and the unrelated Pebble integration test were outside this slice. Factor reset, code replacement, admin policy, and scaffold integration remain open.

## M2 factor reset

Migration 0007 enables the runtime identity to delete a factor and adds the reset audit table. `POST /totp/reset` requires a live completed or password-verified pending session bound to the active factor, the current password, and a newer TOTP step or unused recovery code. A reset from a pending session consumes an attempt from its existing budget. The transaction deletes the factor and its recovery hashes, revokes the account's session, and appends an account-and-time audit record. The response clears the cookie. [Reset setup](../README.md#reset-an-authenticator-factor)

The HTTP regression failed against the preceding build and passed with the digest-verified SurrealDB 4.0.1 server in a network-disabled Linux ARM64 container. Both reset methods succeeded on fresh and 0006-upgraded databases. The upgrade retained existing factors and recovery hashes. The test rejected missing or stale cookies, a wrong password, missing Origin, ambiguous proof fields, a spent recovery code, a previously accepted TOTP step, and an exhausted pending challenge. Re-enrollment rejected both spent and previously unused recovery codes and codes generated from the old authenticator secret. Revocation persisted across a restart of the app and database.

Independent review identified a deletion result that allowed a partial reset in the first implementation. The corrected SQL uses the removed records as receipts. The runtime-identity fixture verified atomic rollback on an audit write error and raced reset against pending sign-in completion and fresh password login. The audit table grants the runtime identity create-only access under the migration's permissions.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features totp
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features surrealdb
python3 -B examples/reference-app/tests/session_http.py
python3 -B examples/reference-app/tests/totp_http.py
git diff --check
```

Dependency manifests and the lockfile are unchanged. Broad dependency audits and the unrelated Pebble integration test were outside this slice. Admin policy, scaffold integration, and account-level throttling remain open.

## M2 admin policy

Migration 0008 adds an optional administrator flag to user records. Operators assign it through the administrative database client. The runtime identity has read-only access to user records. The TOTP profile mounts a read-only `/admin` check behind a shared session guard. It requires a live, completed session bound to the active enrollment and current admin membership. A password-only session can enroll an authenticator through the normal flow. [Administrator access](../README.md#verify-administrator-access)

The new HTTP regression failed against the preceding build and passed on fresh and 0007-upgraded databases with the digest-verified SurrealDB 4.0.1 server in network-disabled Linux ARM64 containers. GET and HEAD denied passwords alone, pending cookies, completed non-admin sessions, and cookies revoked by factor reset. Completed admin sign-ins by TOTP and recovery code were accepted. The upgrade preserved a legacy password-only session's application access and denied its admin access after a membership grant. Removing membership took effect on the next admin request. The SurrealDB-only build did not mount the admin check.

Independent review verified the guard's SQL using the runtime identity. The fixture confirmed that the runtime identity could neither grant nor revoke membership and that expired sessions and sessions bound to an inactive or replaced enrollment were denied.
The existing HTTP enrollment, recovery, replay, and reset regression also passed with the updated session lookup.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features totp
cargo +1.100.0 build --locked --offline -j 2 -p mira-reference-app --features surrealdb
python3 -B examples/reference-app/tests/session_http.py
python3 -B examples/reference-app/tests/admin_http.py
python3 -B examples/reference-app/tests/totp_http.py
git diff --check
```

Dependency manifests and the lockfile are unchanged. Broad dependency audits and the unrelated Pebble integration test were outside this slice. Scaffold integration and model-driven administration remain open.

## M2 scaffold authentication

`mira new` embeds the reference authentication and admin route sources and their versioned migrations in each generated app. The default build retains the minimal liveness profile. The generated `totp` build uses the package name for its namespace and database, and the generated README documents operator provisioning without default administrator credentials. All mounted admin requests require a current grant and a completed session bound to the active TOTP enrollment. [Scaffold setup](../README.md#scaffold-a-minimal-app)

The scaffold regression failed against the preceding CLI and passed with the new CLI. It checked the generated feature, authentication sources and migrations, then built the minimal app offline and verified loopback liveness. A separate fresh scaffold built and passed five Rust tests with `totp`. Its migration command applied all eight migrations to the package-named database and skipped them on rerun. The reference namespace remained untouched. The generated TOTP profile rejected non-loopback startup.

The admin HTTP suite ran against that generated binary and the digest-verified SurrealDB 4.0.1 server in a network-disabled Linux ARM64 container. The operator-provisioned first admin could enroll. Both GET and HEAD on `/admin` denied the password-only cookie, the enrollment cookie after confirmation, and the pending login cookie. A completed TOTP or recovery sign-in granted access. Reset revoked it, and a second-factor-authenticated non-admin remained denied. The generated app also passed the HTTP enrollment, replay, recovery, and reset regression.

Independent review confirmed source and migration reuse, no administrator role changes through the runtime identity, and the feature boundary. The verification lockfile matched the workspace registry versions and checksums. Standalone lockfile resolution can select different transitive versions in other caches. The generated README calls for review of that resolution. Authentication over HTTPS and model-driven admin are outside this loopback slice.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
cargo build --locked --offline -p mira-cli
python3 -B crates/mira-cli/tests/scaffold.py /out/debug/mira
cargo +1.100.0 generate-lockfile --offline
cargo +1.100.0 test --locked --offline --features totp -j 2
cargo +1.100.0 build --locked --offline --features totp -j 2
python3 -B examples/reference-app/tests/admin_http.py
python3 -B examples/reference-app/tests/totp_http.py
git diff --check
```

The three standalone Cargo commands ran in the generated project. The workspace lockfile is unchanged. Broad dependency audits and the unrelated Pebble integration test were outside this slice.

## M2 HTTPS authentication

The reference and generated TOTP profiles support supplied-certificate HTTPS on a fixed port. The shared request guard derives Host and Origin from the validated certificate name and listener port. HTTPS cookie issuance, rotation, and clearance use `__Host-mira_session` with `Secure`, `HttpOnly`, and `SameSite=Strict`. The HTTPS and loopback token digests are separate, so sessions require a fresh sign-in when switching transports. [HTTPS admin setup](../README.md#run-the-totp-admin-flow-over-https)

The previous generated binary refused a valid TLS startup configuration. The updated generated app passed with a synthetic certificate chain and the digest-verified SurrealDB 4.0.1 server in a network-disabled Linux ARM64 container. GET and HEAD on `/admin` returned 401 with password-only and pending cookies. Completed TOTP and recovery sessions returned 204. Non-admin and reset sessions were denied. The suite verified Secure cookie flags on login, challenge completion, recovery, logout, and reset. A plaintext request to the TLS port was rejected. An incorrect Host and a wrong-scheme Origin were rejected despite matching forwarding headers. Relabeling a live token for the other transport was denied in both directions.

Loopback session checks, the generated app's HTTPS TOTP and recovery regression, and the existing 24 supplied-certificate startup denials passed. Independent review covered listener authority, middleware placement, cookie flags, token isolation, and the unchanged admin policy. The workspace lockfile and dependency manifests are unchanged. This slice verifies direct TLS. Authentication with ACME or reverse-proxy TLS remains open.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
cargo test --locked --offline --features totp -j 2
cargo build --locked --offline --features totp -j 2
python3 -B crates/mira/tests/https.py /out/debug/scaffold-auth
python3 -B examples/reference-app/tests/session_http.py
python3 -B examples/reference-app/tests/admin_http.py
python3 -B examples/reference-app/tests/totp_http.py
git diff --check
```

The standalone Cargo commands ran in the generated project. The HTTP session suite used loopback, and the admin and TOTP suites used the valid TLS listener and trusted synthetic CA. The combined Rust suite left its existing Pebble fixture ignored. Broad supply-chain audits were outside this change.

## M2 reverse-proxy authentication

The proxy listener marks HTTPS requests only after checking the actual TCP peer against the configured allowlist and accepting one matching forwarded scheme and authority. It strips forwarding headers before routing. The auth policy requires that marker in proxy mode, checks the canonical Host and Origin, and uses the Secure HTTPS cookie mode for issuance, rotation, and clearance. [Proxy setup](../README.md#serve-behind-a-reverse-proxy)

The previous generated TOTP binary rejected proxy mode. The updated generated app passed the admin suite through a TLS-terminating proxy using a synthetic certificate chain and the digest-verified SurrealDB 4.0.1 server in a network-disabled Linux ARM64 container. GET and HEAD on `/admin` denied password-only and pending sessions, accepted completed TOTP and recovery sign-ins, and denied non-admin and reset sessions. Login, second-factor completion, logout, and reset used Secure cookies. A direct unlisted peer received 308 to the configured HTTPS origin and no Set-Cookie, even with matching forwarded headers, a spoofed proxy IP, and a valid completed admin cookie. A wrong-scheme Origin through the trusted edge was denied. The existing minimal-app proxy regression also passed.

Independent review verified the peer check, request marker, canonical Host and Origin, Secure cookies, and unchanged second-factor authorization. No dependency or migration changes were needed. The backend link carries HTTP after TLS termination and must remain reachable only by the configured proxies.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --locked --offline -j 2 -p mira-reference-app --features surrealdb
cargo test --locked --offline --features totp -j 2
cargo build --locked --offline --features totp -j 2
python3 -B crates/mira/tests/proxy.py /mira-scaffold-proxy --auth
python3 -B crates/mira/tests/proxy.py /mira-scaffold-proxy-minimal
git diff --check
```

The standalone Cargo commands ran in the generated project. Broad dependency audits and the existing Pebble integration fixture were outside this slice.

## M2 ACME authentication

The generated and reference TOTP profiles use the lowercased ACME hostname on public HTTPS port 443 for Host and Origin checks. Local port forwarding leaves the public origin unchanged. The auth policy uses the existing Secure HTTPS cookie mode. [Operator setup](../README.md#run-the-totp-admin-flow-over-https)

The previous generated binary rejected ACME mode at startup. The regression uses a synthetic cached certificate and the digest-verified SurrealDB 4.0.1 binary in a network-disabled Linux ARM64 container. Before a certificate is available, the HTTP listener returns 404 for admin and login requests and the TLS handshake fails. With a valid certificate, plaintext requests receive a canonical 308 redirect and no cookie, even when they carry a valid completed admin cookie and spoof HTTPS forwarding headers. Over TLS, GET and HEAD on `/admin` return 401 with password-only and pending sessions and 204 after TOTP or recovery for a current administrator. The fixture checks Secure cookie flags on login, session rotation, logout, and factor reset.

Independent review checked the TLS router boundary, canonical authority, cookie mode, and admin session policy. The HTTP fixture exercises both the canonical and an untrusted Host. The separate Pebble lifecycle suite verifies local HTTP-01 issuance, cached restart, renewal, outage, expiry, and recovery. Public Let's Encrypt staging and broad dependency audits remain outside this slice. Workspace manifests, the lockfile, and migrations are unchanged.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo build --locked --offline -p mira-cli
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
cargo test --locked --offline --features totp,acme -j 2
cargo build --locked --offline --features totp,acme -j 2
python3 -B crates/mira/tests/acme_auth.py /out/debug/scaffold-auth
python3 -B crates/mira/tests/acme.py /path/to/pebble /path/to/pebble-challtestsrv
cargo build --locked --offline -p mira-reference-app
python3 -B crates/mira/tests/https.py target/debug/mira-reference-app
git diff --check
```

The standalone Cargo commands ran in the generated project. All seven generated-app unit tests passed, as did the scaffold smoke test and all 24 supplied-certificate startup denials.

A follow-up ran a freshly generated `scaffold-auth` from empty ACME state in a network-disabled Linux ARM64 container with digest-verified Pebble v2.10.3 and SurrealDB 4.0.1. A disposable source copy configured the loopback Pebble directory and its API trust root. Pebble performed three HTTP-01 checks against the app's listener and marked the authorization valid. The same app process saved the issued certificate and served the matching leaf over verified TLS. The plaintext listener returned 404 before issuance and a canonical 308 afterward, with no session cookie even when replaying a completed admin cookie. The HTTPS regression confirmed Secure session cookies, 401 for password-only and pending sessions on GET and HEAD `/admin`, and 204 after completed TOTP or recovery for a current administrator. [Pebble release](https://github.com/letsencrypt/pebble/releases/tag/v2.10.3)

The repeatable integration now provisions its own database, builds the scaffold and CA configuration in a temporary directory, and asserts issuance and the admin boundary while the same process stays running. The command passed in the network-disabled Linux ARM64 container with inherited proxy settings and Pebble's forced-validation flag supplied to exercise fixture isolation. The refactored Pebble lifecycle fixture also passed on ARM64 macOS. Independent review covered the fixture's trust inputs, process boundaries, and assertions. Formatting, Python syntax, and diff checks passed.

```sh
python3 -B crates/mira/tests/acme_pebble_auth.py /path/to/pebble /path/to/pebble-challtestsrv /path/to/surreal
```

CI defines a separate **Live Pebble TOTP integration** job for pushes to `main` and same-repository pull requests. It verifies the pinned fixture digests before extraction or execution and fetches locked Cargo dependencies before starting the network-disabled ARM64 test container. The patched database fixture stays private, and the download URL is available only to the retrieval step. The hosted run needs the `MIRA_SURREAL_FIXTURE_URL` Actions secret. [CI workflow](../.github/workflows/ci.yml) · [Setup](../README.md#run-the-totp-admin-flow-over-https)

The local replay used retained downloads, verified all three digests, fetched into an empty Cargo cache, and passed the integration using the CI container command. A modified archive failed verification before extraction. The missing-secret check, workflow shell syntax, ShellCheck, and independent review passed.

The hosted ARM64 job passed on attempt 2 for commit `860a9d8`. GitHub verified all three fixture digests and passed the HTTP-01 and TOTP integration in the loopback-only container. The SurrealDB asset is stored in a private release alongside its license and lockfile patch. This attempt used an expiring signed HTTPS download in `MIRA_SURREAL_FIXTURE_URL`. Future runs require a fresh signed URL or durable authenticated access. [Hosted job](https://github.com/compfaculty/Mira/actions/runs/47551535710/job/145772980326)

The durable download workflow is prepared locally. It uses a pinned GitHub App action to mint a short-lived Contents read token scoped to the fixture repository and restricts authenticated downloads to that repository's release asset API. Local tests rejected invalid URLs and missing tokens, then verified the three fixtures after an authenticated download. Independent review and the check that the loopback-only command matches the hosted baseline passed. Hosted configuration and the rerun are pending GitHub App registration and installation approval.

## M2 graceful shutdown

The initial change covered loopback HTTP and supplied-certificate HTTPS in the reference app and CLI scaffold. On Ctrl-C or Unix SIGTERM, the listener closes and active HTTP requests have up to ten seconds to drain. The server closes idle connections, cancels unfinished TLS handshakes, and cancels remaining server-owned HTTP connections at the deadline. Existing `Server::serve` callers remain signal-neutral. [Shutdown contract](../docs/specs/web-foundations.md#https)

The loopback regression against the previous source reset an in-flight upload instead of returning its response. On ARM64 macOS, the updated fixture passed in both modes. It observed the listening socket and idle keep-alive connection close, completed an upload after SIGINT, and verified that an unfinished upload was disconnected at the deadline after SIGTERM.

The generated-app smoke test, all 24 supplied-certificate startup denials, and the Pebble issuance, renewal, and expiry regression passed locally.

Independent review identified the process-wide lifetime of Tokio signal handlers. The opt-in API confines that change to foreground apps and embedders that explicitly select it. SHA-256 checks of cached `errno 0.3.15` and `signal-hook-registry 1.4.8` matched the lockfile. Existing package versions are unchanged. Cargo audit, deny, and vet were unavailable locally.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
python3 -B crates/mira/tests/shutdown.py
cargo build --locked --offline -p mira-cli -p mira-reference-app -j 2
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
python3 -B crates/mira/tests/https.py target/debug/mira-reference-app
python3 -B crates/mira/tests/acme.py /path/to/pebble /path/to/pebble-challtestsrv
git diff --check
```

The follow-up extends the same drain to reverse-proxy mode and both ACME listeners. The proxy uses the accepted TCP peer for its existing forwarding checks. ACME cancels issuance or renewal at shutdown and holds the state lock until both listeners finish draining. Independent static review found no blocking issues in peer trust, cancellation, or state lifetime. The Cargo manifests and lockfile are unchanged.

On ARM64 macOS with Rust 1.100.0, the extended shutdown test reproduced an in-flight upload reset on the prior proxy path. With the fix, real sockets verified that Ctrl-C drained an in-flight upload and SIGTERM canceled a stalled upload at the ten-second deadline in all four modes. It also verified closure of the ACME HTTP-01 listener and its idle connection. The proxy denial-path suite passed against the reference app. Digest-verified Pebble v2.10.3 verified clean exit during cold-start issuance with the CA paused, followed by successful HTTP-01, cached restart, renewal, outage, expiry, and recovery.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo build --locked --offline -p mira-cli -p mira-reference-app -j 2
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
python3 -B crates/mira/tests/shutdown.py
python3 -B crates/mira/tests/proxy.py target/debug/mira-reference-app
python3 -B crates/mira/tests/acme.py /path/to/pebble /path/to/pebble-challtestsrv
git diff --check
```

These checks passed locally. The doc-test command found zero doctests. Hosted CI and public Let's Encrypt staging were outside this verification. Cargo audit, deny, and vet were unavailable locally.

## M3-01 admin metadata registration

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
git diff --check
```

With the original `Cargo.lock`, formatting and the diff check exited 0. Both Clippy commands and both test commands exited 101 because Cargo required a lockfile entry for the new workspace member.

With only the generated local `mira-admin` package entry temporarily present, all five Cargo commands above exited 0. The workspace tests passed 18 tests, including 13 admin tests, with one existing ignored shutdown fixture. The doc-test command found zero doctests. The focused command below also passed all 13 admin tests with the temporary entry.

```sh
cargo test -p mira-admin --locked --offline -j 2
git diff --exit-code -- Cargo.lock
```

The lockfile diff command exited 0 after the original lockfile was restored. The current checkout includes the local `mira-admin` entry. [Current locked checks](#m3-02a-admin-server-contract)

## M3-02a admin server contract

`mira-admin` validates bounded list queries and typed create and update inputs using the registry's field capabilities. The service checks model and action grants and direct record-ID grants before storage. The store contract applies tenant and row predicates during reads and writes. Mutations stage metadata-only audit in the same transaction as model changes. [Admin server contract](../docs/specs/admin.md#server-contract)

Eight new synthetic tests cover scoped list and detail, create/update/delete, field and query tampering, model/action/record denials, stale and missing targets, audit redaction, and rollback on audit or commit failure. Independent review examined the authorization gates, projection and redaction, and transaction failure paths. It found no blocking issues. Rendering is covered by [M3-02b](#m3-02b-admin-html-boundary). M3-02c verified real adapter scope enforcement, audit durability, and the [mounted HTTP matrix](#m3-02c-mounted-admin-and-surrealdb-audit).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-admin --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
git diff --check
git diff --exit-code -- Cargo.lock
```

Each command exited 0. The workspace suite passed 26 tests with one existing ignored shutdown fixture. The focused suite passed 21 tests. The doc-test run found zero doctests. `cargo tree -p mira-admin --locked --offline` exited 0 and listed only `mira-admin`. Cargo audit, deny, and vet were unavailable locally. The dependency manifests and lockfile have no changes.

## M3-02b admin HTML boundary

ADR 0005 was approved on 2026-12-06. The dependency-free dispatcher adds index, list, detail, create, edit, and delete-confirmation views with a same-origin stylesheet, bounded URL-encoded input, session-bound CSRF verification, contextual escaping, and defensive response headers. Edit forms require the read and update scopes to intersect in one store lookup. Mutation authorization, auditing, and transaction handling remain in `AdminService`. [HTML boundary](../docs/specs/admin.md#html-boundary)

Eleven new dispatcher tests use the synthetic M3-02a principals and store. They cover scoped links and views, 303 redirects, stylesheet delivery, stored and reflected XSS, CSP, session and principal CSRF denials, field tampering, redaction, and accessible markup. Independent review identified response-body exposure in debug output and duplicate controls for repeated capability names. Both were fixed and covered by regression checks. The list can make up to three scope reads per row. M3-02c limits real pages to 20 rows and applies a two-second deadline to GET dispatch.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-admin --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
git diff --check
git diff --exit-code -- Cargo.lock
```

All eight commands exited 0. The workspace suite passed 37 tests with the existing shutdown fixture ignored. The focused suite passed 32 tests. The doc-test run found zero doctests. `cargo tree -p mira-admin --locked --offline` listed only `mira-admin`. The manifest and lockfile have no changes. Cargo audit, deny, and vet were unavailable locally.

## M3-02c mounted admin and SurrealDB audit

The reference and scaffold TOTP profiles mount the admin behind the existing Host, Origin, and completed administrator session checks. The sole registered model is `mira_item`, with owner-scoped queries and title-only forms. Migration 0010 adds the owner index, append-only audit table, and synchronous audit acknowledgment. The adapter consumes an ID-only receipt in the same transaction, so an audit permission denial or constraint error rolls back the item write. The runtime role has create-only audit permissions.

Independent review found that a request could hold the upload open across session revocation. The adapter now limits body reads to five seconds and revalidates the administrator after buffering. The HTTP test waits for `100 Continue`, revokes membership, and observes 401 with the database unchanged. Review also identified two availability cases fixed in the adapter. Legacy IDs unsupported by the HTML boundary are filtered before pagination, and an unacknowledged item create returns 503.

On ARM64 macOS, the requested offline checks exited 0. The default workspace suite passed 37 tests and the TOTP/ACME suite passed 53, each with one existing ignored shutdown fixture. The doc-test suite found zero doctests. The scaffold smoke test required local loopback access, then passed. Default dependency-tree checks excluded both `mira-admin` and `surrealdb`. The sole lockfile change is the optional internal `mira` → `mira-admin` edge. Cargo audit, deny, and vet were unavailable locally.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-reference-app --features surrealdb --locked --offline -j 2
cargo test --workspace --features mira-reference-app/totp,mira-reference-app/acme --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo build --locked --offline -p mira-cli -p mira-reference-app --features mira-reference-app/totp -j 2
python3 -B crates/mira-cli/tests/scaffold.py target/debug/mira
git diff --check
```

The live tests used the digest-verified SurrealDB 4.0.1 ARM64 binary and Pebble v2.10.3 fixtures in disposable network-disabled Linux containers. Each suite received a fresh database and synthetic credentials from its fixture. The CRUD suite passed on a fresh database, on a database upgraded from 0009, and on a generated TOTP app. It verified idempotent migration reruns, real filtered and sorted pagination, CSRF and ownership denials, form and search escaping, silent audit permission denial, audit constraint failure, and append-only permissions. Eight concurrent updates yielded four commits and four 409 conflicts on the fresh reference database, three commits and five conflicts on the upgraded database, and four commits and four conflicts on the generated app. Each committed write produced one audit entry and conflicting transactions produced none. The Pebble run generated a separate TOTP/ACME app and exercised `admin_http.py` after successful local HTTP-01 issuance.

```sh
python3 -B /source/examples/reference-app/tests/session_http.py
python3 -B /source/examples/reference-app/tests/totp_http.py
python3 -B /source/examples/reference-app/tests/admin_http.py
python3 -B examples/reference-app/tests/admin_crud_http.py /fixtures/surreal /target/debug/mira-reference-app
python3 -B examples/reference-app/tests/admin_crud_http.py /fixtures/surreal /target/debug/mira-reference-app --upgrade
python3 -B /source/examples/reference-app/tests/admin_crud_http.py /fixtures/surreal /target/debug/m3-admin-fixture --database m3-admin-fixture
python3 -B /source/crates/mira/tests/proxy.py /target/debug/mira-reference-app --auth
python3 -B crates/mira/tests/acme_pebble_auth.py /fixtures/pebble /fixtures/pebble-challtestsrv /fixtures/surreal
```

The first TLS proxy replay reached the shared login budget and the test proxy dropped the upstream `Retry-After` header. The fixture now forwards it alongside the HTML security headers and preserves the advertised HEAD content length. The proxy replay passed after this correction. All live commands listed above passed.

## Canceled multi-engine coding agent pilot

The owner canceled the multi-engine pilot before any changes were accepted. Mira now follows the [Codex workflow](../AGENTS.md#codex-workflow), including focused tests and independent review for security-sensitive changes. Credit savings were unmeasured.

### Task 1. Clarify the liveness quickstart

Selected the [README quickstart](../README.md#quickstart) for a one-line clarification that distinguishes HTTP 200 from the `ok` response body. Prepared a synthetic example in a disposable directory outside the Mira checkout. The bundled Junie CLI listed `junie-lite`, but the run stopped with `Cannot find authorization` before producing a response. An isolated Air session could not be established from the folder picker. No Mira content was submitted to Junie.

The retry was canceled before Junie produced a diff. `cargo test -p mira --locked --offline` passed both HTTP tests during the initial attempt, including the status and body assertion.

## M4-01a job contract and worker

`mira-execution` registers versioned typed jobs and defines atomic claims, lifetime attempt fencing, retry budgets, cancellation, authorized dead-letter redrive, and outbox deduplication. The bounded Tokio worker renews leases and surfaces handler and storage failures. The test store exercises competing claims and outbox writes using an authoritative simulated clock and transactional in-memory state. [Execution specification](../docs/specs/execution.md#m4-01a-job-contract)

On ARM64 macOS with pinned Rust 1.100.0, each command below exited 0. The workspace tests passed 53 tests with one existing shutdown fixture ignored. The focused suite passed 16 tests, including recovery after a dropped worker, stale-attempt rejection, timeout and lost acknowledgements, cancellation races, and attempt deadline enforcement. The doc-test run found zero doctests.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-execution --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
git diff --check
```

Independent source review checked lease and cancellation guards, outbox staging, and redrive authorization. The implementation exposes the full enqueue-time policy to adapters, checks the confirmed lease window at handler entry, and documents the store's separate fence and cancellation errors. `cargo tree -p mira-execution --locked --offline -e normal,build` exited 0 and resolved the existing Tokio 1.54.1 pin and its already locked support crates. The lockfile adds only the local crate entry. Cargo audit, deny, and vet were unavailable locally. This slice’s recovery evidence is in-memory. [M4-01b database verification](#m4-01b-surrealdb-job-store-and-restart)

## M4-01b SurrealDB job store and restart

The opt-in SurrealDB adapter uses the M4-01a state machine and a persisted revision to fence each write. The guarded job update and any outbox or redrive audit insert commit in the same server-side transaction. Conflict retries are bounded. The only lockfile change is the optional edge to the existing SurrealDB SDK pin. The default execution graph resolves Tokio only. The adapter requires a trusted worker principal scoped to a dedicated database and a server clock that does not step backward. [Execution specification](../docs/specs/execution.md#surrealdb-adapter)

The offline local commands below each exited 0 on ARM64 macOS using Rust 1.100.0. The default workspace suite passed 53 tests with the existing shutdown fixture ignored. The SurrealDB feature suite passed the 16 core execution tests and left the live fixture for explicit invocation. The doc-test run found zero doctests. Cargo audit, deny, and vet were unavailable locally.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-execution/surrealdb,mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --doc --locked --offline --features mira-execution/surrealdb -j 2
cargo tree -p mira-execution --locked --offline -e normal,build --depth 1
cargo tree -p mira-execution --locked --offline --features surrealdb -e normal,build --depth 1
git diff --check
```

The retained server binary matched the ADR 0004 SHA-256. The live check exited 0 with one test passed in 2.63 seconds. It ran in a network-disabled Linux ARM64 container with the approved SurrealDB 4.0.1 binary, SurrealKV synchronous writes and Rust 1.100.0. The fixture killed the database process after the first worker staged an effect, then restarted it on the same data directory. A fresh worker reclaimed the persisted lease and ran attempt 2. Attempt 1 was rejected while attempt 2 was still running, and attempt 2 deduplicated the persisted effect. The fixture also verified migration replay without sequence reset, concurrent enqueue deduplication, one winner across eight racing claims, conflicting outbox bytes, cancellation racing with effect staging, retry exhaustion, redrive authorization and audit rollback.

```sh
shasum -a 256 /private/tmp/mira-pebble-digest-check.OCFGwc/surreal
MIRA_EXECUTION_SURREAL_BINARY=/fixtures/surreal cargo test -p mira-execution --features surrealdb --test surreal_restart --locked --offline -j 2 -- --ignored --nocapture
```

Independent review checked the revision guard, expiry timing, and atomic effect and audit writes. The final design performs the expiry check and commit in one database request and keeps the adapter's database session scoped independently of the caller's session. [M4-02 workflow recovery](#m4-02-durable-workflows)

## M4-02 durable workflows

The SurrealDB execution adapter persists immutable linear plans, job outcomes, named waits, event receipts, and cursors. Workflow polling discovers actionable runs from storage. Each step activation and event acceptance commits in one revision-guarded transaction. Workflow job steps reuse the existing job worker and outbox. No dependency or lockfile changes were required. [Workflow specification](../docs/specs/execution.md#m4-02-durable-workflows)

The offline local commands below each exited 0 on ARM64 macOS with Rust 1.100.0. The default workspace passed 54 tests with the existing shutdown fixture ignored. The SurrealDB feature suite passed 17 tests and left the two live restart fixtures for explicit invocation. The doc-test run found zero doctests. Cargo audit, deny, and vet were unavailable locally.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy --workspace --all-targets --locked --offline --features mira-execution/surrealdb,mira-reference-app/totp,mira-reference-app/acme -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --doc --locked --offline --features mira-execution/surrealdb -j 2
git diff --check
git diff --exit-code -- Cargo.lock
```

The digest matched ADR 0004. Both live tests passed in 4.00 seconds in a network-disabled Linux ARM64 container using the approved SurrealDB 4.0.1 binary, SurrealKV synchronous writes, and Rust 1.100.0. The workflow fixture applied migration 0002 over a populated job schema and settled the existing job. It restarted the database after job settlement, after persisting a wait, and after event acceptance. A fresh session discovered a runnable workflow, recovered its job checkpoint, resumed the wait, and deduplicated the accepted event after restart. It also verified concurrent advancement, concurrent and out-of-order events, event rollback on checkpoint failure, and the database's terminal guard against legacy job writers. The existing lease and outbox restart fixture also passed. Server lifecycles are serialized in the suite after an earlier parallel startup produced a connection refusal. Each fixture still runs its application-level race tests concurrently.

```sh
shasum -a 256 /private/tmp/mira-pebble-digest-check.OCFGwc/surreal
MIRA_EXECUTION_SURREAL_BINARY=/fixtures/surreal cargo test -p mira-execution --features surrealdb --test surreal_restart --locked --offline -j 2 -- --ignored --nocapture
```

Independent review checked the revision guard, event scope and ownership receipts. The adapter uses application-driven polling of persisted state. Event producers can retry early deliveries against their exact wait position.

## M4-03 worker settlement and restart coverage

Paused-time tests reproduced a worker holding a slot past lease expiry during stalled settlement and a delayed poll reporting the wrong timeout. Independent review identified the delayed-poll case. Renewals and settlement now share one deadline, with lease expiry winning ties. The store remains authoritative after a lost acknowledgement. No schema, dependency or public signature changes.

On 2026-12-16 the following checks passed locally with Rust 1.100.0. The workspace passed 56 tests with one shutdown fixture ignored. The SurrealDB feature suite passed 19 tests with two live fixtures ignored. The documentation run found zero doctests.

```sh
cargo fmt --all -- --check
cargo test -p mira-execution --locked --offline --test contract settlement
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy -p mira-execution --features surrealdb --all-targets --locked --offline -j 2 -- -D warnings
```

The existing private-fixture CI job runs the feature suite and explicitly selects the ignored restart tests in a separate network-disabled container. YAML parsing, Bash syntax and five simulated output checks passed. The guard rejects either missing test, both missing tests and a failing command. The previously recorded local server binary was unavailable. Live and hosted verification of this revision remain pending. Cargo audit, deny and vet were unavailable.

## M5-01a isolated Infinity runtime

On 2026-12-16 all three [local runtime tests](../experiments/infinity-local/tests/local.rs) passed on three consecutive runs. The complete checkpoint resumed a pending tool result. A second restoration with the processed input ID removed exposed duplicate model input. See [observations, limitations and reproduction](../docs/research/infinity-report.md#m5-01a-local-runtime-probe). No paid calls or production adapter were involved.

The experiment used the pinned Linux ARM64 Rust image with networking disabled and a disposable build cache. The image omitted Clippy. The matching ARM64 component was verified against the installed Rust 1.100.0 distribution manifest and extracted inside a disposable container. Independent review prompted explicit input-count assertions and a child-process deadline.

```sh
# From the repository root
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo tree --workspace --locked --offline -e normal,build --prefix none
git diff --exit-code -- Cargo.lock
# In the isolated experiment directory
timeout 120 cargo test --offline --locked -j 3 --test local
timeout 180 cargo clippy --locked --offline --tests -j 3 -- -D warnings
```

## M5-01b durable turns

On 2026-12-16 the [turn store](../docs/specs/execution.md#m5-01b-durable-turns) passed the [live recovery test](../crates/mira-execution/tests/surreal_restart/agent.rs) three consecutive times and again with both existing restart fixtures. Each run applied the new schema twice, forced a rollback after the head write and killed the database four times. Two sessions competed on the same input, the same dispatch and different inputs at the same revision. Cross-scope reads and dispatches failed to access the original turn. Revocation survived restart. Replaying a committed reservation or receipt after discarding the original outcome returned the existing result.

The approved server digest matched ADR 0004. The live suite ran on Linux ARM64 with networking disabled, the pinned Rust image and a private SurrealDB 4.0.1 binary. All three fixtures passed in 4.96 seconds. Hosted CI has not been run. The test uses synthetic opaque history and simulates a lost acknowledgement by replaying after commit. Actual Infinity checkpoint integration remains open. Independent review highlighted the need for live policy checks at the destination and competing revisions in the test.

Local Rust 1.100.0 checks passed. The default workspace passed 56 tests with one shutdown fixture ignored. The execution feature suite passed 20 tests with three live tests selected separately. Documentation tests had zero cases. The dependency lockfile is unchanged. Audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo clippy -p mira-execution --all-targets --features surrealdb --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --features mira-execution/surrealdb --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
git diff --exit-code -- Cargo.lock
# In the isolated container with MIRA_EXECUTION_SURREAL_BINARY set
timeout 300 cargo test --locked --offline -j 3 -p mira-execution --features surrealdb --test surreal_restart -- --ignored --test-threads=1
```

## M5-01c durable Infinity checkpoint

On 2026-12-16 the isolated ARM64 Linux [durable probe](../docs/research/infinity-report.md#m5-01c-durable-infinity-checkpoint) passed on three consecutive live runs, each with three hard database restarts. The feature suite passed four tests and the default probe passed three. The existing execution restart suite passed all three tests after extracting a shared server fixture. The server digest matched ADR 0004. The runtime used a fake provider, a separately committed synthetic destination and no network egress.

Independent review identified an ordering defect. The first negative test stored an incorrect result before validating it. The harness now checks the scoped action and destination receipt before completion. The bad receipt leaves the turn dispatched so recovery can record the original result. Cancellation was verified while the tool awaited dispatch. Interruption of an executing external action remains untested.

The workspace passed 56 tests with one shutdown fixture ignored. The execution feature suite passed 20 tests before the separate live run. Formatting and Clippy passed. The root lockfile and no-AI graph are unchanged. All 310 Linux ARM64 registry archives matched the durable probe lockfile checksums. No fresh audit, deny or vet results were available.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo clippy -p mira-execution --all-targets --features surrealdb --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
git diff --exit-code -- Cargo.lock
# Isolated execution fixture
timeout 300 cargo test --locked --offline -j 3 -p mira-execution --features surrealdb --test surreal_restart -- --ignored --test-threads=1
# Isolated experiment directory
timeout 180 cargo clippy --locked --offline --tests --features durable -j 3 -- -D warnings
timeout 300 cargo test --locked --offline -j 3 --test local
timeout 360 cargo test --locked --offline -j 3 --features durable --test local
timeout 360 cargo test --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
```

## M5-01d provider budgets and approvals

On 2026-12-16 all nine focused [policy tests](../docs/research/infinity-report.md#m5-01d-provider-budgets-and-approvals) passed in the isolated Linux ARM64 fixture. The default probe passed 12 tests. The durable profile passed 13 and its live SurrealDB restart test passed separately. Both profiles passed Clippy. The mock used synthetic token counts and prices with no external provider calls.

Independent review prompted a test with actual output exceeding the requested cap and a matching usage report. The tests check the exact retained reservation after invalid reporting, stream interruption or cancellation. The mock provider receives no request after admission denial. Expired, modified and replayed tool requests leave the dispatch queue empty. These checks are process-local. Durable enforcement remains M5-02 work.

The root workspace passed 56 tests with one shutdown fixture ignored. The root manifest and lockfile are unchanged. Infinity and RAP remain absent from the normal and build graph. The experiment lockfile adds one direct edge to the existing futures-util pin. Registry entries and the Linux ARM64 package counts are unchanged. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test --workspace --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
git diff --exit-code -- Cargo.toml Cargo.lock
# Isolated experiment directory
timeout 180 cargo clippy --locked --offline --tests -j 3 -- -D warnings
timeout 300 cargo test --locked --offline -j 3 --test local policy
timeout 300 cargo test --locked --offline -j 3 --test local
timeout 180 cargo clippy --locked --offline --tests --features durable -j 3 -- -D warnings
timeout 360 cargo test --locked --offline -j 3 --features durable --test local
timeout 360 cargo test --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
```

## M5-02 durable policy

On 2026-12-16 the [execution policy store](../docs/specs/execution.md#m5-02-durable-policy) passed the [live policy test](../crates/mira-execution/tests/surreal_restart/policy.rs) with four hard database restarts in an offline Linux ARM64 container. The server digest matched ADR 0004. Two workers competed for admission, settlement and dispatch. Injected write failures rolled back both the initial debit and the later refund. Replays after simulated acknowledgement loss preserved the balance and spent nonce. Scope, argument, version, expiry, permission and limit checks rejected invalid requests.

Independent review identified an exhaustive enum compatibility issue. Both pending modes now share the existing public state. The store enforces the mode internally. The race test accepts either guard rejecting the losing dispatch and requires exactly one winner. The trusted host still supplies authenticated approvals and verified charges. Typed tools, cancellation and optional runtime integration remain open.

The workspace passed 56 tests with one separate shutdown fixture ignored. The execution feature suite passed 21 tests and all four live tests passed separately. Formatting, Clippy and doc checks passed. No Infinity or RAP appeared in the workspace normal or build graph. Cargo.lock was unchanged. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo test -p mira-execution --features surrealdb --locked --offline -j 2 admission_requires_positive_bounds_and_checked_token_sum
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --features mira-execution/surrealdb --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy -p mira-execution --all-targets --features surrealdb --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
git diff --exit-code -- Cargo.lock
# Network-isolated container with MIRA_EXECUTION_SURREAL_BINARY set
timeout 300 cargo test --locked --offline -j 3 -p mira-execution --features surrealdb --test surreal_restart -- --ignored --test-threads=1
```

## M5-02 typed tools and cancellation

On 2026-12-16 the [typed runtime](../docs/specs/execution.md#m5-02-typed-tools-and-cancellation) passed the [framework checks](../crates/mira-execution/tests/surreal_restart/runtime.rs) within the live policy test. They cover strict decoding, version mismatch, grant withdrawal, cancellation, supervisor loss, timeout, backpressure, malformed receipts and successful completion without replay. Review identified an unbounded cancellation path. Admission now precedes database writes and early cancellation checks the exact protected turn.

The [isolated Infinity run](../docs/research/infinity-report.md#m5-02-typed-tools-and-cancellation) verified the durable mock budget, completion, cancellation before approval and cancellation after a destination commit. The original receipt was reconciled after restart. An interrupted provider stream retained its full hold. The experiment remains isolated and uses no production provider.

The workspace passed 56 tests with the separate shutdown fixture ignored. The execution feature suite passed 21 tests and all four restart tests passed in a network-disabled Linux ARM64 container. The isolated default and durable profiles passed 12 and 13 tests respectively. The live Infinity test passed separately. Both manifests and lockfiles were unchanged. No Infinity or RAP appeared in the workspace normal or build graph. Formatting, doc checks and Clippy passed. The container used the cached Clippy archive verified against the Rust 1.100.0 manifest. Cargo audit, deny and vet remain unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --features mira-execution/surrealdb --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy -p mira-execution --all-targets --features surrealdb --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
git diff --exit-code -- Cargo.toml Cargo.lock experiments/infinity-local/{Cargo.toml,Cargo.lock}
git diff --check
# Network-isolated container with MIRA_EXECUTION_SURREAL_BINARY set
timeout 300 cargo test --locked --offline -j 3 -p mira-execution --features surrealdb --test surreal_restart -- --ignored --test-threads=1
cd experiments/infinity-local
timeout 360 cargo test --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
timeout 300 cargo test --locked --offline -j 3 --test local
timeout 300 cargo test --locked --offline -j 3 --features durable --test local
timeout 240 cargo clippy --locked --offline -j 3 --tests --features durable -- -D warnings
timeout 240 cargo clippy --locked --offline -j 3 --tests -- -D warnings
```

## M5-02 restored provider accounting

On 2026-12-16 the [isolated recovery test](../docs/research/infinity-report.md#m5-02-restored-provider-accounting) initially reported zero durable calls spent for two restored requests. Both now use the original scoped budget. The synthetic run allows three requests, each with the existing 8,192-token context limit. Four hard database restarts verified exact accounting and replay denial. Independent review prompted separate checks for existing reservations and an exhausted call limit. Admission correlates the final message within a trusted thread. Recovering a settled response before checkpoint persistence remains open.

The network-disabled ARM64 fixture passed 12 default tests, 14 durable tests and the separately selected live recovery test. Both experiment profiles passed Clippy. The workspace passed 56 tests with the separate shutdown fixture ignored. The execution feature passed 21 tests. The separate framework restart suite was unchanged and was not rerun for this experiment-only change. Formatting, workspace Clippy, execution Clippy and doc checks passed. Manifests and lockfiles were unchanged. Infinity and RAP remained absent from the workspace normal and build graph. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --features mira-execution/surrealdb --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy -p mira-execution --all-targets --features surrealdb --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
git diff --exit-code -- Cargo.toml Cargo.lock experiments/infinity-local/{Cargo.toml,Cargo.lock}
git diff --check
# Isolated Linux ARM64 fixture with MIRA_EXECUTION_SURREAL_BINARY set
cd experiments/infinity-local
timeout 360 cargo test --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
timeout 300 cargo test --locked --offline -j 3 --test local
timeout 300 cargo test --locked --offline -j 3 --features durable --test local
timeout 240 cargo clippy --locked --offline -j 3 --tests --features durable -- -D warnings
timeout 240 cargo clippy --locked --offline -j 3 --tests -- -D warnings
```

## M5-02 settled response recovery

On 2026-12-16 the new regression first timed out waiting for a settled tool call after checkpoint loss. With [response recovery](../docs/specs/execution.md#response-recovery), the [isolated Infinity run](../docs/research/infinity-report.md#m5-02-settled-response-recovery) passed across five hard database restarts. The test discarded the in-memory turn before persistence and rebuilt it from trusted redelivery data and retained chunks without a provider handle. The original charge remained unchanged. Later text rounds also replayed from storage.

The framework restart suite exercised usage-only operation on 0004, repeated migration to 0005, rollback on response insertion failure, concurrent settlement, scope isolation and conflicting replay. Independent review prompted binding at reservation, rejection of usage-only settlement for bound calls and rollout guidance for older workers. The experiment rejects malformed or trailing chunks, inconsistent usage and same-length request changes.

The workspace passed 56 tests with the separate shutdown fixture ignored. Execution passed 22 feature tests and all four live tests. The isolated default and durable suites passed 12 and 15 tests respectively. Live Infinity recovery passed separately. Formatting, Clippy and doc checks passed. The workspace normal and build graph excludes Infinity and RAP. Both manifests and lockfiles were unchanged. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test -p mira-execution --features surrealdb --locked --offline -j 2 response_and_binding_share_a_nonempty_bounded_envelope
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --features mira-execution/surrealdb --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy -p mira-execution --all-targets --features surrealdb --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
git diff --exit-code -- Cargo.toml Cargo.lock experiments/infinity-local/{Cargo.toml,Cargo.lock}
git diff --check
# Network-disabled Linux ARM64 fixture with MIRA_EXECUTION_SURREAL_BINARY set
timeout 300 cargo test --locked --offline -j 3 -p mira-execution --features surrealdb --test surreal_restart -- --ignored --test-threads=1
cd experiments/infinity-local
timeout 360 cargo test --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
timeout 300 cargo test --locked --offline -j 3 --test local
timeout 300 cargo test --locked --offline -j 3 --features durable --test local
timeout 240 cargo clippy --locked --offline -j 3 --tests --features durable -- -D warnings
timeout 240 cargo clippy --locked --offline -j 3 --tests -- -D warnings
```

## M5-02 provider reconciliation

On 2026-12-16 a [lost stream](../docs/research/infinity-report.md#m5-02-provider-reconciliation) left a pending hold after restart despite a separately committed final receipt. The new [reconciliation operation](../docs/specs/execution.md#reconciliation-before-settlement) resolved the charge and retained the validated result without issuing another generation. Missing final evidence leaves the hold intact. [Framework checks](../crates/mira-execution/tests/surreal_restart/reconciliation.rs) covered competing reconcilers, a conflicting normal settlement, invalid receipts, unavailable evidence, cancellation and timeout. Independent review prompted a separate receipt database with a viewer account and bounded fields.

Verification used a clean archive of `a2a5fae` with only the M5-02 code and tests overlaid to exclude parallel CLI, dependency, CI and reference-app changes. The workspace passed 56 tests with one separate shutdown fixture ignored. Execution passed 22 feature tests and four live restart tests. The isolated experiment passed 12 default tests, 16 durable tests and the separate live recovery test. Formatting, Clippy and doc checks passed. The normal and build graph excluded Infinity and RAP. No migration or dependency changes were needed for reconciliation. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test -p mira-execution --features surrealdb --locked --offline -j 2
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --features mira-execution/surrealdb --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo clippy -p mira-execution --all-targets --features surrealdb --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
# Network-disabled Linux ARM64 fixture with MIRA_EXECUTION_SURREAL_BINARY set
timeout 300 cargo test --locked --offline -j 3 -p mira-execution --features surrealdb --test surreal_restart -- --ignored --test-threads=1
cd experiments/infinity-local
timeout 360 cargo test --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
timeout 300 cargo test --locked --offline -j 3 --test local
timeout 300 cargo test --locked --offline -j 3 --features durable --test local
timeout 240 cargo clippy --locked --offline -j 3 --tests --features durable -- -D warnings
timeout 240 cargo clippy --locked --offline -j 3 --tests -- -D warnings
```

## M5-02 request admission

On 2026-12-17 the [isolated consumer](../docs/research/infinity-report.md#m5-02-request-admission) accepted an injected earlier message when the final input matched. The failing assertion in `admission_rejects_injected_history_before_reservation` reproduced this at the shared slot. [Admission](../docs/specs/execution.md#infinity-request-admission) now compares the entire ordered history and registered tools before reservation or replay. Independent review prompted separate checks for a changed final input and a changed tool description. The preamble still comes from the pinned runtime on first use.

The isolated worktree started at `1751c88`. No workspace code, manifests, locks or migrations changed. Rust 1.100.0 ran 57 workspace tests with one unrelated shutdown fixture ignored. Doc checks selected zero examples. The normal and build dependency graph excluded Infinity and RAP. The [network-disabled Linux ARM64 probe](../docs/research/infinity-report.md#reproduction) passed 12 default tests, 17 durable tests and the separately selected live test with the verified server. Seven altered requests left the provider queue empty and the budget row absent. Both profiles passed Clippy after supplying the missing Linux component inside the container from a cached archive verified against the pinned Rustup manifest. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
# Inside the isolated fixture from experiments/infinity-local
cargo test -q --locked --offline -j 3 --features durable --test local
cargo test -q --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
cargo test -q --locked --offline -j 3 --test local
cargo clippy -q --locked --offline -j 3 --tests --features durable -- -D warnings
cargo clippy -q --locked --offline -j 3 --tests -- -D warnings
```

## M5-02 first-use system prompt

On 2026-12-18, `first_thread_request_rejects_an_untrusted_preamble` failed against `c119166` because a thread request without a system prompt passed the shared slot. The [new rule](../docs/specs/execution.md#first-use-system-prompt-validation) checks the base digest and both thread IDs before a fresh request or replay. The [fixture and dependency evidence](../docs/research/infinity-report.md#m5-02-first-use-system-prompt) records the pin and unchanged package and feature sets. No workspace dependency, public API or schema changed.

Independent review prompted direct slot assertions and a malformed host ID with both prompt IDs changed to match. A valid control passed in a fresh tenant. Six preamble changes and the seven existing history and tool mutations failed admission, left no budget row and sent no mock request. The live test recovered the original prompt after restart. This covers the synthetic root thread only.

The workspace passed 57 tests with the unrelated shutdown fixture ignored. Doc checks selected zero examples. The normal and build graph excluded Infinity and RAP. In the network-disabled Linux ARM64 fixture, 18 durable tests, the separate live recovery test and 12 default tests passed. Both profiles passed Clippy with the cached Rust 1.100.0 component verified against the pinned Rustup manifest. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
# In the isolated fixture from experiments/infinity-local
cargo test -q --locked --offline -j 3 --features durable --test local
cargo test -q --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
cargo test -q --locked --offline -j 3 --test local
cargo clippy -q --locked --offline -j 3 --tests --features durable -- -D warnings
cargo clippy -q --locked --offline -j 3 --tests -- -D warnings
```

## M5-02 bounded host inputs

On 2026-12-18 the original Infinity sender at `36a9edc` accepted an extra input while a provider request was pending. The [new host gate](../docs/specs/execution.md#bounded-host-input-admission) rejected 64 submissions during the stall and admitted the next input after completion. Recovery still delivered the verified result and confirmation with one duplicate before each. The hard cap is two batches of at most two messages per handle. [Scope and limitations](../docs/research/infinity-report.md#m5-02-bounded-host-inputs)

Independent review prompted a distinct double-finish error and stricter text-only tool results. Tests also exercised malformed batches, a dropped wait, the four-second duplicate-only timeout, exhausted capacity and shutdown. The network-disabled ARM64 fixture passed 15 default tests, 21 durable tests and the separate live restart test. Both profiles passed Clippy using the verified Rust 1.100.0 component.

The unchanged workspace passed 57 tests with the unrelated shutdown fixture ignored. The doc check selected zero examples. The normal and build graph excluded Infinity and RAP. No dependencies, lockfiles, schemas or public interfaces changed. Cargo audit, deny and vet were unavailable.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path experiments/infinity-local/Cargo.toml -- --check
cargo test --workspace --locked --offline -j 2
cargo test --workspace --doc --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo tree --workspace --locked --offline -e normal,build --prefix none
# In the isolated fixture from experiments/infinity-local
cargo test -q --locked --offline -j 3 --features durable --test local
cargo test -q --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
cargo test -q --locked --offline -j 3 --test local
cargo clippy -q --locked --offline -j 3 --tests --features durable -- -D warnings
cargo clippy -q --locked --offline -j 3 --tests -- -D warnings
```

## M5-03 dependency isolation

On 2026-12-18 a regression test injected `rap-client` separately into each reference-app graph. Both cases incorrectly returned success because the earlier five-profile checker omitted those invocations. The [CI job](../.github/workflows/non-ai-dependency-isolation.yml) now runs the tests and checks all seven graphs.

`python3 -B -m unittest scripts/test_check_non_ai_dependencies.py` and the same command with `-O` passed six tests each. `CARGO_NET_OFFLINE=true python3 -B scripts/check_non_ai_dependencies.py` passed default, minimal, `mira-execution/surrealdb`, `mira-reference-app/surrealdb`, `mira-reference-app/totp`, `mira/admin` and `mira/acme`. The [scope](../docs/04-security.md#non-ai-dependency-isolation) excludes dev edges and the isolated Infinity workspace. Hosted verification and the authorized agent admin view remain open.

## Work log

| Date | Task | Evidence | Result / next step |
|---|---|---|---|
| 2026-12-02 | Initial planning pack | README, AGENTS, specs and roadmap | Ready for baseline audit |
| 2026-12-02 | SurrealDB-first M0 research | Pinned source comparison, isolated check results and proposed ADR 0004 | Clean Axum + SurrealDB recommended conditionally; PostgreSQL remains the fallback for owner review |
| 2026-12-02 | SurrealDB artifact triage | 17 dispositions, capability checks, BSL distribution review | Tested SurrealDB pin remains blocked; baseline awaiting owner approval |
| 2026-12-02 | Patched SurrealDB candidate | [Build, advisory and runtime verification](../docs/research/surrealdb-patched-build.md) | Three open matches resolved in the local development rebuild. Release qualification and baseline approval pending |
| 2026-12-02 | Optimized SurrealDB release candidate | [Release verification and residual triage](../docs/research/surrealdb-patched-build.md#optimized-release-verification) | Bounded ARM64 release build, server and SDK checks, and independent restore passed. Baseline approval pending |
| 2026-12-02 | Private-use scope and M2 web foundations | Roadmap, backlog, web foundations spec and governance | Distribution review deferred; HTTPS and TOTP planned for M2 |
| 2026-12-04 | ADR 0004 approval and M1 HTTP baseline | Locked workspace build, route tests, loopback smoke, artifact digest | M1-01 done. M1-02 in progress |
| 2026-12-04 | Minimal CI workflow | YAML validation, local workflow commands, independent review | Hosted CI and full supply-chain checks pending |
| 2026-12-04 | GitHub README and verification badges | Hosted CI run #1 and measured library line coverage | Hosted CI passed. Both route tests ran under coverage instrumentation |
| 2026-12-04 | M2-01 initial SurrealDB integration | [SDK build, regression, HTTP smoke, and graph verification](#m2-surrealdb-reference-profile) | Server fixture and SDK-enabled app verification passed |
| 2026-12-04 | M2-01 versioned migrations and CRUD | [Fresh, upgrade, rollback, and HTTP verification](#m2-reference-migrations-and-crud) | Reference app acceptance passed |
| 2026-12-05 | M2-02 reference sessions and CRUD authorization | [Session, ownership, and denial-path verification](#m2-reference-sessions-and-authorization) | Loopback reference profile passed. Production auth remains open |
| 2026-12-05 | M2-03 minimal app scaffold | [Offline build, input checks, and HTTP smoke](#m2-minimal-app-scaffold) | Generated project built and served liveness |
| 2026-12-05 | M2-04 supplied-certificate HTTPS | [Startup denials, TLS transport, and independent review](#m2-supplied-certificate-https) | Scaffold and default reference app passed. ACME and proxy work remain open |
| 2026-12-05 | M2-04 ACME HTTP-01 | [Pebble issuance, renewal, outage, expiry, and recovery](#m2-acme-http-01) | Local lifecycle verified. Public staging and production enablement remain open |
| 2026-12-05 | M2-04 reverse-proxy HTTPS | [Proxy TLS, origin redirects, and header denials](#m2-reverse-proxy-https) | Local proxy verified. Public ACME staging remains open |
| 2026-12-05 | M2-05 authenticator enrollment | [QR decode, valid-code activation, and denial paths](#m2-authenticator-enrollment) | Loopback enrollment verified. Second-factor sign-in and recovery remain open |
| 2026-12-05 | M2-05 authenticator sign-in | [Pending-session denial, concurrent verification, restart replay, and upgrade](#m2-authenticator-sign-in) | Loopback enforcement verified. Recovery, admin policy, and scaffold integration remain open |
| 2026-12-05 | M2-05 recovery codes | [One-time issuance, concurrent redemption, restart replay, and upgrade](#m2-recovery-codes) | Loopback recovery verified. Factor reset, admin policy, and scaffold integration remain open |
| 2026-12-05 | M2-05 factor reset | [Both proof methods, session revocation, and replacement-factor denial](#m2-factor-reset) | Loopback reset verified. Admin policy and scaffold integration remain open |
| 2026-12-05 | M2-05 admin policy | [Password-only and pending denial, completed admin access, revocation, and upgrade](#m2-admin-policy) | Default loopback admin guard verified. Scaffold integration remains open |
| 2026-12-05 | M2-05 scaffold authentication | [First-admin enrollment and completed-sign-in enforcement](#m2-scaffold-authentication) | Loopback scaffold integration verified |
| 2026-12-05 | M2-05 HTTPS authentication | [Secure cookies, direct TLS, and admin denial paths](#m2-https-authentication) | Generated admin flow verified over supplied-certificate HTTPS |
| 2026-12-05 | M2-05 reverse-proxy authentication | [Secure cookies, peer trust, and admin denial paths](#m2-reverse-proxy-authentication) | Generated admin flow verified through a TLS-terminating proxy |
| 2026-12-05 | M2-05 ACME authentication | [Pebble HTTP-01, Secure cookies, and admin denial paths](#m2-acme-authentication) | Generated app obtained a certificate and completed the admin flow in the same process |
| 2026-12-05 | M2-06 shutdown across server modes | [Signal, proxy trust, and Pebble verification](#m2-graceful-shutdown) | All four modes drained requests and enforced the deadline |
| 2026-12-05 | M2-02 password sign-in timing | [Argon2 fallback and denial-path verification](#password-sign-in-timing) | Verified default-cost mitigation. Production rate limiting and wider policy remain open |
| 2026-12-06 | M2-02 HTTPS login limits | [Shared budgets, rollback, and restart verification](#https-login-rate-limiting) | Reference and generated apps passed. Wider authorization policy remains open |
| 2026-12-06 | M2-02 HTTPS enrollment and reset limits | [Shared password budgets and verification](#shared-https-password-budgets-for-enrollment-and-reset) | Reference and generated apps passed the cross-route regression. Wider authorization policy remains open |
| 2026-12-06 | M3 admin | [Mounted CRUD and audit](#m3-02c-mounted-admin-and-surrealdb-audit) | Reference and generated apps verified |
| 2026-12-06 | M4-01 jobs | [Durable store](#m4-01b-surrealdb-job-store-and-restart) | Lease recovery, outbox and redrive verified |
| 2026-12-07 | M4-02 workflows | [Durable workflows](#m4-02-durable-workflows) | Restart and event deduplication verified |
| 2026-12-16 | M4-03 worker settlement | [Regression checks](#m4-03-worker-settlement-and-restart-coverage) | Local checks passed, hosted restart verification pending |
| 2026-12-16 | M5-01a Infinity local probe | [Offline recovery and denial tests](#m5-01a-isolated-infinity-runtime) | Complete checkpoint resumed. Partial state loss duplicated input. M5-01b next. |
| 2026-12-16 | M5-01b durable turns | [Database recovery](#m5-01b-durable-turns) | Storage verified. Connect the offline runtime in M5-01c. |
| 2026-12-16 | M5-01c durable Infinity checkpoint | [Recovery and cancellation](#m5-01c-durable-infinity-checkpoint) | Pending action and receipt recovered. M5-01d next. |
| 2026-12-16 | M5-01d provider budgets and approvals | [Policy verification](#m5-01d-provider-budgets-and-approvals) | Local spike verified. Persist policy state in M5-02. |
| 2026-12-16 | M5-02 durable policy | [Store verification](#m5-02-durable-policy) | Local recovery verified. Integrate typed tools and cancellation next. |
| 2026-12-16 | M5-02 typed tools and cancellation | [Runtime verification](#m5-02-typed-tools-and-cancellation) | Local checks passed. Production Infinity integration remains deferred. |
| 2026-12-16 | M5-02 restored provider accounting | [Recovery evidence](#m5-02-restored-provider-accounting) | Three rounds shared one budget. Cover response loss after settlement next. |
| 2026-12-16 | M5-02 settled response recovery | [Recovery evidence](#m5-02-settled-response-recovery) | Missing tool checkpoint rebuilt locally. Ambiguous pre-settlement outcomes remain open. |
| 2026-12-16 | M5-02 provider reconciliation | [Lost stream verification](#m5-02-provider-reconciliation) | Recovered an independently recorded response. Inconclusive evidence keeps the hold. |
| 2026-12-17 | M5-02 request admission | [History and tool checks](#m5-02-request-admission) | Verified the synthetic root thread. First-use prompt validation remains open. |
| 2026-12-18 | M5-02 first-use system prompt | [Prompt evidence](#m5-02-first-use-system-prompt) | Pinned the mock prompt. Production policy and queue limits remain open. |
| 2026-12-18 | M5-02 bounded host inputs | [Queue evidence](#m5-02-bounded-host-inputs) | Verified host overload and recovery. Internal and observer traffic remain open. |
| 2026-12-18 | M5-03 dependency isolation | [Standalone graph verification](#m5-03-dependency-isolation) | Dedicated CI checks keep Infinity and RAP outside non-AI workspace profiles. |
