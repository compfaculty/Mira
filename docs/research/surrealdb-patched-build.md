# SurrealDB 4.0.1 patched M0 build

Date: 2026-12-02. Scope: the three server findings left open in the [adoption review](surrealdb-adoption-review.md). The owner subsequently approved the optimized build for private self-hosting. [ADR 0004](../adr/0004-baseline-selection.md)

## Candidate and dependency evidence

The official latest stable release was v4.0.1. Its source pin `1126de4046e33b8e677fb587d700c827c0050b4a` and upstream `main` at `1b73f91bc12f462ba6eb9cd792d3e8f3336fb619` both locked `url 2.5.8` and `zstd-safe 7.3.0`. The candidate uses the v4.0.1 source pin with a [lockfile-only patch](surrealdb-4.0.1-cargo-lock.patch). No upstream Rust source or manifest changes are needed. [Official releases](https://github.com/surrealdb/surrealdb/releases) · [Upstream main lock](https://github.com/surrealdb/surrealdb/blob/1b73f91bc12f462ba6eb9cd792d3e8f3336fb619/Cargo.lock)

| Finding | Patched, active dependency evidence |
|---|---|
| [RUSTSEC-2026-0403](https://rustsec.org/advisories/RUSTSEC-2026-0403.html), legacy streaming decompression | The ARM64 server graph has `zstd-safe 7.4.1` and `8.2.0`. RustSec lists both series as fixed at those versions. |
| [RUSTSEC-2026-0398](https://rustsec.org/advisories/RUSTSEC-2026-0398.html), seekable decompression | The same two patched `zstd-safe` versions cover this advisory. |
| [RUSTSEC-2026-0592](https://rustsec.org/advisories/RUSTSEC-2026-0592.html), URL origin recursion | The ARM64 graph resolves only the patched `url 2.5.9`. |
| [RUSTSEC-2026-0391](https://rustsec.org/advisories/RUSTSEC-2026-0391.html), adjacent zstd context reuse | The same build upgrades the 0.13 line to `zstd 0.13.4` and retains the already-patched `0.14.3`. |

The lock also moves `form_urlencoded` to 1.2.3 and records Cargo resolver changes to the locked `bindgen → syn` and `tempfile → getrandom` edges. The patch captures the exact resolution. SHA-256 of the modified lock is `157f410c2f27ab7d69ba2934577b2bc1e665b6a023832d3b59a4afaa99d32a26`.

The downloaded patched sources agree with the advisory dispositions. The zstd-safe streaming wrapper checks the result before accepting output positions. The zstd wrapper resets a borrowed encoder or decoder session before reuse. The URL crate resolves a blob origin without recursively following nested blob URLs. [zstd-safe source](https://docs.rs/crate/zstd-safe/7.4.1/source/src/lib.rs) · [zstd wrapper](https://docs.rs/crate/zstd/0.13.4/source/src/stream/raw.rs) · [URL release](https://github.com/servo/rust-url/releases/tag/v2.5.9)

`cargo-audit 0.23.0` against RustSec commit `9f3c50ad6a9b0dd1c74c5a15e16df52c7e29604c` found none of these four IDs in the full, patched workspace lock. The workspace scan exited 1 for other findings. Cross-checking the scan by package and version against the 500 pairs in the active ARM64 normal/build tree left one vulnerability match, `ammonia 4.2.4` ([RUSTSEC-2026-0533](https://rustsec.org/advisories/RUSTSEC-2026-0533.html)), and 13 distinct warnings across `chrono`, `humantime`, `smartstring`, `heapless`, and `rustix`. Keep the sanitizer denial and escaped rendering. The scoped tree excludes rmcp, Wasmtime, and the flagged RSA dependency. The SDK review remains separate.

## Build and runtime verification

- The locked, offline build exited 0. Its compiler log records the patched URL and both patched zstd versions. The exact ARM64 executable reports `4.0.1` and has SHA-256 `fdc7cd3da9abad810b5dc037a17f4f04d789e570dfc2e8653740ba0fe849f18a`. ELF dynamic dependencies consist of libc, libm, and libgcc. `cargo-audit bin` exited 2 because the executable lacks recoverable Rust dependency metadata. Verification uses the locked graph, the build log, and the digest of the binary actually tested.
- The [M0 Record fixture](../../python/mira_tools/research/m0_record_checks.py) and Rust remote SDK smoke both exited 0 against that executable. Persistent SurrealKV used `sync=every` in a disposable, network-disabled container. The fixture covered populated schema migration, permission denials, search, atomic audit, concurrent claims, stale settlement, forced restart, and HTTP logical restore. The SDK covered bound parameters, typed decoding, and transaction cancellation over WebSocket.
- A benign gRPC capabilities request returned status 0. MCP returned HTTP 404. The sanitizer invocation and Surrealism module definition were rejected. The first startup attempt rejected `--deny-scripting` because scripting was compiled out. The passing run omitted that flag and retained `--deny-net --deny-http=mcp --deny-experimental=surrealism --deny-funcs=string::html::sanitize`.

These results are for the unoptimized development build. The optimized build was verified separately below.

## Optimized release verification

The unmodified upstream release settings use fat LTO and one codegen unit. That attempt exited 101 after rustc received SIGKILL while compiling `surrealdb-core` near the 7.75 GiB Docker VM memory limit. It produced no final executable. The bounded `--release` build exited 0 in 11 minutes 11 seconds with cross-crate LTO disabled and 16 codegen units. It retained upstream `opt-level=3`, `panic=abort`, stripping, the reviewed lockfile, and the same `storage-surrealkv,cli` features.

- The exact optimized executable reported `4.0.1 for linux on aarch64`. SHA-256 is `fcd3daedd6153c53da44846da549ff5ba1d80d6694a3b20afde400124282d0f6`. ELF inspection confirmed AArch64 and only libc, libm, and libgcc as shared dependencies. The offline binary scanner exited 2 because it could not recover Rust dependency metadata. The locked build, feature-scoped dependency tree, and tested binary digest establish the evidence for this artifact.
- The `Record` fixture and Rust SDK WebSocket smoke passed against the optimized binary. The same run verified forced restart, job fencing, workflow resume, logical backup/import into a separate SurrealKV instance, and the restored audit and workflow state. The two database containers had no external networking or host bind mounts.
- Uncompressed and zstd-compressed gRPC capability requests returned status 0. The selected build returned HTTP 404 on MCP and rejected Surrealism plus both function and method forms of the HTML sanitizer. These checks validate the tested server configuration. Production ingress policy and performance remain for the deployment review.

Raw build and runtime output, feature trees, audit results, and the tested release binary are retained under `/private/tmp/mira-m0-rebuild.pUWXwjaC/output`. This is a local ARM64 artifact. Artifact delivery and maintenance arrangements remain open.

## Reproduction

Use a disposable checkout of the pinned tag. Apply the exact patch to that checkout only, then confirm the lock hash before fetching. The build uses Linux ARM64 on `rust@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea` (`rustc 1.100.0`), the upstream `surreal-db` package, and only the `storage-surrealkv,cli` features. Fetch public inputs separately. Run build and audit containers with networking disabled, a read-only source and Cargo cache, a separate writable target directory, and no credentials or Docker socket.

```sh
git apply --unidiff-zero /absolute/path/to/surrealdb-4.0.1-cargo-lock.patch
sha256sum Cargo.lock
cargo fetch --manifest-path "$manifest" --locked --target aarch64-unknown-linux-gnu
# From a neutral working directory inside the offline build container:
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_INCREMENTAL=false
export CARGO_BUILD_JOBS=4 RUST_MIN_STACK=8388608
cargo tree --manifest-path "$manifest" --locked --offline -p surreal-db \
  --no-default-features --features storage-surrealkv,cli \
  --edges normal,build --target aarch64-unknown-linux-gnu
cargo build --manifest-path "$manifest" --locked --offline -p surreal-db \
  --bin surreal --no-default-features --features storage-surrealkv,cli
cargo-audit audit --no-fetch -d "$advisory_db" --file "$lock" --json
```

This recipe pins the inputs and reproduces the selected dependency graph. It does not establish independently reproducible binary bytes.

For the bounded optimized build, use the same locked inputs and isolation. Cargo's release profile retains `opt-level=3`, `panic=abort`, and stripping. These overrides adjust code generation for the build VM:

```sh
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cargo build --manifest-path "$manifest" --locked --offline --release -p surreal-db \
  --bin surreal --no-default-features --features storage-surrealkv,cli
```

## Residual server and SDK triage

Rechecked the exact server lock and remote `surrealdb 4.0.1` SDK lock with RustSec at `9f3c50ad6a9b0dd1c74c5a15e16df52c7e29604c`. The remote SDK uses `protocol-ws,rustls` without default features. Its lock SHA-256 is `58ee1bc2b45ebc59389031f0bb693b1f0ebbdc9f832df78b0964a99d9d1d0dc1`. Package findings were intersected by name and version with the Linux ARM64 normal/build trees. The workspace audit exited 1. The SDK audit exited 0 and retained warnings. The selected server tree has one vulnerability match and 13 informational warnings. The selected SDK tree has zero vulnerability matches and 11 informational warnings. The SDK lock's `atomic-polyfill 1.0.3` and `heapless 0.6.1/0.7.17` findings fall outside that ARM64 build. This assessment is limited to the reviewed graph and deployment controls.

| Match | Exposure and disposition |
|---|---|
| [RUSTSEC-2026-0533](https://rustsec.org/advisories/RUSTSEC-2026-0533.html), server `ammonia 4.2.4` | **Conditional.** The vulnerable HTML sanitizer is present. Function and method syntax resolve to `string::html::sanitize`; the capability deny rejected both with harmless input. Keep that denial, escape database strings in Mira views, and restrict direct database access to trusted services and operators. Upgrade to the registry's `4.2.5` or later and retest before enabling database HTML sanitization. |
| [RUSTSEC-2026-0486](https://rustsec.org/advisories/RUSTSEC-2026-0486.html), server `rustix 1.1.5` | **Affected API not observed.** The `fs` feature is enabled. The selected reverse dependencies are SurrealKV, RocksDB compatibility, tempfile, and terminal-size handling. Their inspected source uses locking, file metadata and temporary-file operations, or terminal ioctls. None calls the six affected extended-attribute APIs. The private profile accepts operator-controlled storage and backups. Move to the published `1.1.6` or later in a reviewed lock update. |
| [0574](https://rustsec.org/advisories/RUSTSEC-2026-0574.html), [0575](https://rustsec.org/advisories/RUSTSEC-2026-0575.html), [0576](https://rustsec.org/advisories/RUSTSEC-2026-0576.html), [0578](https://rustsec.org/advisories/RUSTSEC-2026-0578.html), [0579](https://rustsec.org/advisories/RUSTSEC-2026-0579.html), [0580](https://rustsec.org/advisories/RUSTSEC-2026-0580.html), [0581](https://rustsec.org/advisories/RUSTSEC-2026-0581.html) and [0582](https://rustsec.org/advisories/RUSTSEC-2026-0582.html), server and SDK `heapless 0.8.0` | **Affected API not observed.** The sole immediate consumer in both trees is `rstar 0.12.2`. Its source imports the heapless binary heap for nearest-neighbor search. The affected APIs are sorted linked lists, SPSC, index maps, deques and pools. The zeroize feature is absent. The deque conversion entry also lists a function-version range starting at `0.9.2`. |
| [RUSTSEC-2026-0577](https://rustsec.org/advisories/RUSTSEC-2026-0577.html), server and SDK `heapless 0.8.0` | **Reviewed related path.** `rstar` spills its fixed heap through `into_vec()`, which uses the affected owning iterator. The bug requires a panicking element destructor and unwinding. The reviewed heap entries hold a borrowed node and numeric distance, so the triggering destructor is absent. The server profile uses panic abort. The SDK assessment relies on those concrete element types, independent of panic strategy. |
| [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) and [RUSTSEC-2026-0542](https://rustsec.org/advisories/RUSTSEC-2026-0542.html), server and SDK `chrono 0.4.45` and `humantime 2.4.0` | **Maintenance watch.** The advisory entries report maintenance status and list no fixed releases. Keep tracked versions in the inventory and follow upstream replacements or updates. |
| [RUSTSEC-2026-0249](https://rustsec.org/advisories/RUSTSEC-2026-0249.html), server `smartstring 1.0.1` | **Maintenance watch.** The upstream repository is archived. Keep it in dependency monitoring and review replacement through upstream. |

The SDK also includes `heapless 0.9.4` through `rstar 0.14.0`. The older `rstar 0.12.2 → heapless 0.8.0` branch remains through `revision 0.30.0 → geo 0.32.0`. A scratch resolution of the published SDK `4.0.2` retained that older branch. No newer compatible 0.12.x rstar release was listed in the registry. Reassess when upstream's geometry stack moves to a patched heapless. Keep these RustSec entries visible and rerun the source and feature analysis when the target, enabled features, or inbound data boundaries change.

Source checks used the pinned `rstar` nearest-neighbor heap and its backing `heapless` iterator, plus the `rustix` consumers named above. Reproduce the reverse-dependency checks with the same target and normal/build edges as the server tree and `cargo tree --invert heapless@0.8.0`, `--invert rustix@1.1.5`, or `--invert ammonia@4.2.4`. Use the pinned scratch SDK lock to compare the remote-client graph. [rstar nearest-neighbor implementation](https://docs.rs/crate/rstar/0.12.2/source/src/algorithm/nearest_neighbor.rs) · [heapless vector implementation](https://docs.rs/crate/heapless/0.8.0/source/src/vec.rs)
