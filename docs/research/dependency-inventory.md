# M0 dependency inventory

Date: 2026-12-02. See the [source ledger](baseline-report.md#provenance), [risk register](risk-register.md), and [proposed decision](../adr/0004-baseline-selection.md).

## Workspace JSON patch

On 2026-12-18 the workspace updated its four exact `serde_json` requirements from 1.0.154 to 1.0.157. The original lock matched RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659. Only the package version and checksum changed in the root lock. The crates.io archive SHA-256 matched `debc07d7854b58dfc9e9b75c1ed833dbc8fa7e5a1458fc0c7e33d217567eb9cc`, already recorded by the isolated Infinity experiment. The manifest comparison found no runtime dependency or feature changes. The updated build script writes versioned private module files under Cargo's `OUT_DIR`. [Retest and outstanding findings](../../plans/status.md#m1-supply-chain-checks)

## Resolved profiles

These are Linux ARM64 scratch consumer graphs from Cargo metadata. Counts include the scratch package and any packages retained in its filtered graph. Build targets and proc macros identify execution surfaces and can overlap packages. They do not measure runtime size. All eight `cargo metadata` and `cargo tree` calls exited 0. The selected remote SDK profile excluded `surrealdb-engine-local` and `surrealdb-core`.

| Profile | Dependency selection | Packages | Proc macros | Build targets | `cargo check` |
|---|---|---:|---:|---:|---|
| Axum minimal | Axum path pin, no defaults, `http1,tokio` | 37 | 1 | 5 | 0 |
| Axum + SurrealDB | Axum path pin, defaults; `surrealdb=4.0.1`, no defaults, `protocol-ws,rustls`; Tokio `1.54.1` for the SDK smoke | 293 | 18 | 36 | 0; SDK smoke also built and ran |
| Loco + SurrealDB | Loco path pin, no defaults, `cli,generators`; same SurrealDB features | 377 | 27 | 43 | 0 |
| Loco PostgreSQL | Loco path pin, no defaults, `cli,generators,auth_session,db-postgres,worker` | 361 | 34 | 40 | 0 |
| Cot PostgreSQL | Cot path pin, no defaults, `postgres,json` | 270 | 22 | 29 | 101 with `email_address 0.2.10`; 0 in diagnostic with upstream-locked `0.2.9` |
| Laravel PostgreSQL | Core path pin, no defaults, `database-postgres,minijinja` | 334 | 25 | 40 | 0 |
| Reinhardt PostgreSQL | Facade path pin, no defaults, `standard` | 527 | 47 | 72 | 0 |
| Infinity local | Core path pin and provider protocol `mock` | 156 | 14 | 28 | 0 |

Cot's original workspace lock resolved `email_address 0.2.9`. A fresh consumer allowed `0.2.10` and failed at `cot/src/common_types.rs:599` because the return type changed from `String` to `&str`. The diagnostic pinned only that dependency, reproduced the original version, and compiled. No candidate code was patched.

## Build-time and distribution surfaces

- **SurrealDB.** Published `surrealdb-4.0.1.crate` SHA-256 is `27f790a8f785e20bcf43f99407d5932f1bd49d4ec1fc6eca399407ec45246cf1`. The embedded engine is feature-gated. The remote SDK still resolves `surrealdb-engine-api`, `surrealdb-rpc`, `surrealdb-types`, other `surrealdb-*` crates, WebSocket and TLS dependencies. Directly pinning the SDK at 4.0.1 still resolved several SurrealDB transitive crates at 4.0.2. The resolved graph includes `aws-lc-sys`. Review the actual transitive lock and the server image SBOM as separate deliverables before adoption. [SDK manifest](https://github.com/surrealdb/surrealdb/blob/1126de4046e33b8e677fb587d700c827c0050b4a/surrealdb/Cargo.toml)
- **Loco.** No committed root lock at the pin. Its manifest selects Axum, Tower, SeaORM, SQLx, Argon2, and optional Redis/cloud services. `build.rs` can build embedded assets. Generator and scheduler surface includes local file writes and process execution. The PostgreSQL research graph also resolves SQLite native code. The SurrealDB profile used only framework CLI and generator features.
- **Cot.** Root lock has 525 entries, including 509 registry packages. `cot/build.rs` compiles SCSS through Grass; `cot-macros` runs at compile time. The docs site declares two separate Git dependencies and was excluded from the consumer profile. Runtime dependencies include SQLx and tower-sessions. Inspect native SQLite and OpenSSL where actually built.
- **Laravel Rust.** The core lock has 487 entries, including 464 registry packages. Six workspace proc-macro crates cover models, database, HTTP, validation, queue, and core. The skeleton build script tracks migration inputs; its JS lock and npm build require a separate review if included. The skeleton default need for Redis and SQS was excluded from the PostgreSQL consumer.
- **Reinhardt.** No committed root lock at the pin. The checkout contains numerous build scripts, proc macros, tooling and vendored parsers, each with its own review surface. The researched `standard` profile includes native crypto/TLS and additional SQL drivers in its resolved graph.
- **Axum.** The upstream workspace lock has 611 entries, including 552 registry packages, much of which belongs to examples or tests. The reviewed minimal consumer has 37 packages. `axum-macros` is optional in the normal API. Native dependencies from examples are accounted for separately.
- **Infinity.** Upstream workspace lock has 662 entries, including 641 registry packages. The selected core path depends on RAP client/protocol, provider protocol, Rhai, Tokio, and tracing. The daemon can invoke npm with `bundled-web`; the sandbox-local build can invoke external commands. Those components were outside the local core consumer. Preserve the Apache-2.0 license and `NOTICE`. [Runtime assessment](infinity-report.md)

## Advisory and license results

`cargo-audit 0.23.0` ran with 1,596 advisories from RustSec commit `9f3c50ad6a9b0dd1c74c5a15e16df52c7e29604c`, dated 2026-12-02. Its default filters exited 0 on seven research locks and 1 on Reinhardt. Exit 0 still included warnings. Axum+SurrealDB and Loco+SurrealDB reported maintenance warnings for `atomic-polyfill`, `chrono`, and `humantime` and unsoundness warnings for `heapless` ([RUSTSEC-2026-0574](https://rustsec.org/advisories/RUSTSEC-2026-0574.html) through related warnings in the same advisory series). The normal/build graph has `surrealdb-rpc → revision → geo → geo-types → rstar → heapless`. Runtime reachability of the affected operations remains open. Both Loco profiles also warned on `unsafe-libyaml`. Cot warned on `chrono`, `chrono-tz` and `humantime`; Infinity warned on `chrono`, `chrono-tz` and `smartstring`.

The Reinhardt research lock matched `libsqlite3-sys 0.30.1` and `rsa 0.9.10`. Both appear in its target-filtered metadata. Scope the affected features before reconsidering Reinhardt. [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459.html) · [RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html)

The SurrealDB source workspace lock also exited 1. Its matches included `url`, `zstd`/`zstd-safe`, `rmcp`, `wasmtime`/`wasmtime-wasi`, `ammonia`, and cryptographic crates. The OCI registry supplied SPDX and SLSA blobs for ARM64 manifest `sha256:3a9db34b57ae9a4d89bc818691037bfa495bce2871c7a47bec74157fade53a22`. Both blobs matched their OCI content digests and named the tested manifest as subject. SLSA records packaging of a binary from the pinned SHA through upstream's private artifact pipeline. The SPDX document covers the base image and contains no Cargo package references. No independent publisher signature or source-to-binary rebuild was verified.

The actual `/surreal` executable in the tested image has SHA-256 `ef4e1ea67172553fc73b846b8da9e3796bdfd6412a99cb10420ab9438b2497c1`. Offline binary audit exited 1. The executable lacks embedded `cargo auditable` metadata, so the tool recovered a partial inventory of 278 dependencies from binary strings. It reported **17 vulnerability matches and 14 warnings**, including `rmcp 3.5.1`, `wasmtime 48.0.8`, `url 2.5.8`, and `zstd-safe 7.3.0`. Offline index gaps also prevented a complete yank check. The binary scan establishes package-level matches in the actual artifact. A complete dependency inventory and exposure under the selected server configuration remain open. GitHub's release API listed v4.0.1 as the latest stable server release at review time. [Official release](https://github.com/surrealdb/surrealdb/releases/tag/v4.0.1) · [RustSec advisory database](https://rustsec.org/advisories/)

`cargo-deny 0.22.2` checked the filtered license graphs against an illustrative common-license allowlist. Axum minimal, Cot PostgreSQL, and Infinity local exited 0. Both SurrealDB profiles and the Loco, Laravel, and Reinhardt PostgreSQL profiles exited 4. The SurrealDB SDK and nine resolved SurrealDB companion crates had `BUSL-1.1` in their license files. The scan also flagged `CDLA-Permissive-2.0` trust-root data in the affected TLS graphs. The allowlist represents a research check and no owner license decision. Previous upstream lock sightings of `cookie 0.18.2` in Cot and Laravel also warrant a feature-specific review if reusing either. [Pinned SurrealDB license](https://github.com/surrealdb/surrealdb/blob/1126de4046e33b8e677fb587d700c827c0050b4a/LICENSE) · [Cookie advisory](https://rustsec.org/advisories/RUSTSEC-2026-0594.html)

## Commands and retained evidence

Build image `rust@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea` ran `rustc 1.100.0 (0ef1bc386 2026-11-09)`. Only public inputs went through the retrieval stage with network access. Builds used a separate container with `--network none`, a read-only root, read-only sources and registry cache, a dedicated build output and temporary storage. Upstream tests that needed PostgreSQL used the loopback network of the disposable PostgreSQL container. No build or test process received a Docker socket.

```sh
cargo generate-lockfile --manifest-path "$manifest"
cargo fetch --locked --target aarch64-unknown-linux-gnu --manifest-path "$manifest"
cargo metadata --locked --offline --format-version 1 --filter-platform aarch64-unknown-linux-gnu --manifest-path "$manifest"
cargo tree --locked --offline --target aarch64-unknown-linux-gnu --edges normal,build --manifest-path "$manifest"
cargo check --locked --offline --manifest-path "$manifest"
cargo-audit audit --no-fetch -d "$advisory_db" --file "$lock" --json
cargo-audit audit --no-fetch -d "$advisory_db" bin --max-binary-size "$size_bytes" "$surreal_binary"
cargo-deny --manifest-path "$manifest" --offline --locked --config "$policy" check licenses
```

The dependency graphs are fresh consumer resolutions. Upstream test runs also used existing source locks where available. Raw manifests, lockfiles, dependency trees, test output, and scanner results are retained in the local scratch directory `/private/tmp/mira-m0.kH01mcr7/{profiles,build,logs}`. The commands and pins above support a fresh reproduction. Exact resolution depends on the recorded lockfiles as the registry changes.

- `cargo test --locked --offline --manifest-path /m0/axum/Cargo.toml -p axum --lib` exited 101. 315 passed and one failed. `routing::tests::logging_rejections` expected the diagnostic type name `core::convert::Infallible`; Rust 1.100 printed `!`. The HTTP status assertions passed in that test.
- `cargo test --locked --offline --manifest-path /m0/loco/Cargo.toml -p loco-rs --lib --no-default-features --features auth_session auth::` initially exited 101. 99 passed, and three tried to use Testcontainers without a socket. The rerun used the documented `LOCO_TEST_POSTGRES_URL` path and exited 0 with 102 tests passed.
- `cargo test --locked --offline --manifest-path /m0/loco/Cargo.toml -p loco-rs --lib --no-default-features --features db-postgres,worker bgworker::pg::tests` used the same disposable PostgreSQL instance, exited 0, and passed 41 tests. The observed completion/failure write predicates remain a separate design gap.
- `cargo build --locked --offline` for the scratch Axum+SurrealDB consumer and the subsequent WebSocket runtime smoke both exited 0. The smoke exercised a bound query, typed decoding, and transaction cancellation.

The [SurrealDB adoption review](surrealdb-adoption-review.md) records all 17 artifact dispositions and the verified license texts. Full candidate suites, default and combined feature matrices, the open artifact findings, production SBOMs, and owner license clearance remain pending. `cargo vet` was unavailable in the tested environment and no vet records were created.
## M1 HTTP workspace record

The initial [Mira workspace lock](../../Cargo.lock) contains 40 registry packages. The reference app uses Axum 0.8.9 with `http1,tokio` and defaults disabled, plus Tokio 1.54.1. The tests use Tower 0.5.3 with `util`. Mira uses original source, and Cargo resolves the library dependencies from crates.io.

The cached Axum 0.8.9 archive checksum matches the workspace lock, its package metadata identifies the M0 revision `c59208c86fded335cd85e388030ad59347b0e5ae`, and its Rust source matches that checkout. The registry lock uses Axum Core 0.5.6 from `e710a97a5a8e1e2f629f78e0377d7ab17e597eaf`, compared with 0.5.5 from the M0 source checkout. Its archive checksum matches the workspace lock. The source differences are documentation and lint attributes. Both crates retain their packaged MIT license notices. All other third-party package versions and checksums match the M0 minimal consumer lock. [M0 baseline comparison](baseline-report.md#provenance)

Host-filtered Cargo metadata identified the build scripts for `httparse`, `libc`, `proc-macro2`, `quote`, and `serde_core`, plus the `tokio-macros` proc macro. The SurrealDB server retains its [separate patched lock and artifact record](surrealdb-patched-build.md). The SDK is planned for M2. Baseline CI and full policy checks are tracked in [M1-02](../../plans/backlog.md).

## Standalone app resolution on 2026-12-16

The cached crates.io index marked Serde, serde_core and serde_derive 1.0.229 as yanked. The existing workspace lock still built, but a generated app failed at `cargo generate-lockfile --offline` even with the database feature off. Cargo resolves optional dependencies when creating that lock.

The three direct Serde pins in Mira, the reference app and the CLI template now use 1.0.230. The workspace lock changes only these three registry packages and their checksums. All three cached archive SHA-256 values matched the lock. Packaged metadata reports [serde-rs/serde](https://github.com/serde-rs/serde) revision `0233d417233589e5429d6235cacdb93d738d543a`, MIT OR Apache-2.0 and Rust 1.71. The local comparison covered manifest changes, compiler-version handling in the build scripts and selected derive changes. The existing build scripts and proc macro remain build-time dependencies. No upstream signature or advisory verification was performed.

A fresh generated application resolves its own graph against the available registry metadata. The [scaffold check](../../python/mira_tools/integration/cli/scaffold.py) verifies this separately from the locked workspace. Keep dependency edits together for dedicated review.
