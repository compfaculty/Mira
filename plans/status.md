# Current status

Last updated: 2026-12-04.

- Project name and broad product direction: agreed.
- Baseline: owner approved clean Axum and the verified patched SurrealDB 4.0.1 Linux ARM64 build for private self-hosting. [ADR 0004](../docs/adr/0004-baseline-selection.md)
- Database: synthetic SurrealDB and PostgreSQL fixtures passed in M0, including stale-worker denial and restore. The remote SDK smoke passed. The retained SurrealDB artifact digest was confirmed on 2026-12-04. Artifact delivery and maintenance arrangements remain open before deployment. [Patched build](../docs/research/surrealdb-patched-build.md#optimized-release-verification)
- Infinity: preferred external dependency, subject to evaluation; no integration performed.
- Milestone M0: research delivered and baseline gate closed. See the [baseline report](../docs/research/baseline-report.md), [dependency inventory](../docs/research/dependency-inventory.md), [Infinity report](../docs/research/infinity-report.md), and [risk register](../docs/research/risk-register.md).
- Milestone M1: the Rust 1.100.0 workspace builds and the loopback reference app serves a static liveness endpoint. Package publication and API stability decisions remain open.
- Initial target: private self-hosting. Mira's own license and external distribution review are deferred. Applicable upstream terms and notices still apply. See [governance](../docs/07-governance.md).
- M2 scope: built-in HTTPS with supplied certificates or opt-in Let's Encrypt, and built-in user auth with QR-based authenticator-app TOTP. Both are planned in [web foundations](../docs/specs/web-foundations.md) and tracked as M2-04 and M2-05.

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

The [GitHub Actions workflow](../.github/workflows/ci.yml) runs one Ubuntu 24.04 job on pull requests and pushes to `main`. It installs the workspace-pinned toolchain, checks formatting, runs Clippy with warnings denied, and runs locked workspace tests. Checkout is pinned by commit, requests read-only access, and disables credential persistence. Independent static review found no blocking issues. [Checkout revision](https://github.com/actions/checkout/commit/3d3c42e5aac5ba805825da76410c181273ba90b1)

The workflow YAML parsed and its triggers, permissions, checkout settings, and commands matched the intended configuration. The exact workflow commands exited 0 locally with Rust 1.100.0 on ARM64 macOS and a preinstalled compiler and offline Cargo cache. Both route tests passed. GitHub CI run #1 passed on `main` at `9b48e43`, including formatting, Clippy, and locked workspace tests on Ubuntu. [CI run #1](https://github.com/compfaculty/Mira/actions/runs/47355209419)

M1-02 still needs full advisory, license, and vet policy checks. Database integration and a Linux runtime smoke test remain pending.

### Mira core coverage snapshot

The two route tests covered 5 of 5 executable lines in `crates/mira/src/lib.rs` at commit `9b48e43`. The 100% figure covers this library alone. The reference app binary and dependencies fall outside the measurement.

The measurement used Rust 1.100.0, its LLVM coverage tools, and `cargo-llvm-cov` 0.9.1 on ARM64 macOS. The command assumes cached dependencies.

```sh
cargo llvm-cov -p mira --locked --offline -j 2 --json --summary-only
```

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
