# SurrealDB 4.0.1 patched M0 build

Date: 2026-12-02. Scope: the three server findings left open in the [adoption review](surrealdb-adoption-review.md). This is a local research build of SurrealDB Community. ADR 0004 remains proposed.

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
- The [M0 Record fixture](m0-record-checks.py) and Rust remote SDK smoke both exited 0 against that executable. Persistent SurrealKV used `sync=every` in a disposable, network-disabled container. The fixture covered populated schema migration, permission denials, search, atomic audit, concurrent claims, stale settlement, forced restart, and HTTP logical restore. The SDK covered bound parameters, typed decoding, and transaction cancellation over WebSocket.
- A benign gRPC capabilities request returned status 0. MCP returned HTTP 404. The sanitizer invocation and Surrealism module definition were rejected. The first startup attempt rejected `--deny-scripting` because scripting was compiled out. The passing run omitted that flag and retained `--deny-net --deny-http=mcp --deny-experimental=surrealism --deny-funcs=string::html::sanitize`.

The binary is an unoptimized development build. Release-profile reproducibility, deployment qualification, residual advisory review, and owner approval remain open. Raw outputs and the local binary are in `/private/tmp/mira-m0-rebuild.pUWXwjaC/output`.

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
