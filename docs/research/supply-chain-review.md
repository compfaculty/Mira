# Private workspace dependency review

2026-12-19 · [M1-02](../../plans/status.md#m1-supply-chain-checks) · [Security policy](../04-security.md#reproducible-supply-chain-checks)

## Local verification on 2026-12-19

The [pinned tools and workspace commands](../04-security.md#reproducible-supply-chain-checks) ran on ARM64 macOS with Rust 1.100.0. RustSec revision `5b2b7853b` contained 1,662 advisories. Both audits exited 0. SHA-256 checks against each lockfile matched all 378 workspace registry archives and all 367 experiment archives. Matching bytes establish which sources were inspected. They do not certify deployment safety.

| Check | Workspace | Isolated Infinity experiment |
|---|---|---|
| Cargo audit | 30 warnings | 31 warnings |
| Strict cargo-deny | Exit 4 for ten unpublished members, 27 duplicate warnings | Exit 4 for the probe and `mira-execution`, 16 duplicate warnings |
| Private cargo-deny | Passed all four checks and 11 guard tests | Outside the approved private exclusion |
| Cargo vet | Approved checksums passed. Exit 255 for 355 missing deployment reviews | Separate workspace outside the reviewed store |

Run the additional checks from the repository root after fetching the locked experiment inputs. The strict check initially exited 6 because the local `mira-execution` dependency also lacked a version. Pinning `=0.1.0` cleared the wildcard finding without changing the resolved graph.

```sh
cargo audit --file experiments/infinity-local/Cargo.lock
cargo deny --locked --offline --manifest-path experiments/infinity-local/Cargo.toml --config "$PWD/deny.toml" check all
```

### Advisory triage

Both lockfiles contain nine unsoundness warnings for each of `heapless` 0.6.1, 0.7.17 and 0.8.0. The Linux ARM64 feature graphs selected only 0.8.0 among those three. Its immediate consumer, `rstar` 0.12.2, requires 0.8 and uses the binary heap in `src/algorithm/nearest_neighbor.rs`. We matched both crates' Rust sources and manifests to the locked archives. The [previous API review](surrealdb-patched-build.md) and this inspection found no direct use of the reported operations in that consumer. Recheck indirect use and other targets before release. A move to 0.9 requires an upstream dependency change.

The other warnings concern maintenance of `atomic-polyfill`, `chrono`, `humantime` and, in the experiment, `chrono-tz`. The Linux ARM64 graphs omit `atomic-polyfill`. The SDK graph includes `chrono` and `humantime`. Reassess replacements with the SDK and Infinity maintainers. No advisory was ignored.

## License decisions

| Packages | Evidence and disposition |
|---|---|
| SurrealDB SDK 4.0.1 and nine companions at 4.0.2 | [ADR 0004](../adr/0004-baseline-selection.md#security-and-distribution-disposition) covers private self-hosting. The [policy](../../deny.toml) identifies BUSL-1.1 by file and limits acceptance to the ten reviewed versions. Recheck on version or license change and before distribution or a hosted database offering. |
| Ten Mira workspace members | All inherit `publish = false` and lack a distribution license. ADR 0004 defers that choice. The owner approved a private CI exclusion for verified Mira members only. The [guard](../../python/mira_tools/checks/private_deny.py) checks the actual Cargo metadata before enabling it. The default release check remains strict. |
| `webpki-roots` 0.26.11 and 1.0.12 | Both declare CDLA-Permissive-2.0. The owner approved these two versions only. Preserve the [agreement](../../notices/CDLA-Permissive-2.0.txt) with shared data under [section 2.1](https://cdla.dev/permissive-2-0/). |

The SDK license detector scored 0.87 against the 0.93 threshold. We compared the crates.io archives with the checksums in `Cargo.lock`, then hashed each archived `LICENSE`. All ten matched the [previously reviewed text](surrealdb-adoption-review.md#bsl-11-and-mira-distribution) with SHA-256 `c6ced847ed26f18394b2bfdd73909f50b0a394d639305d592136014a5e6d262a`. The scanner uses its own file hash `0xd8f74b3a`. The confidence threshold stays unchanged. Apache-2.0 package `surrealdb-protocol` 0.14.1 is outside the exceptions.

Both trust-root archives matched the lockfile. Their license files share SHA-256 `e271993808fec50ab29350b39539cdec611a9103f827e0aa26d61da70e2d33f8`. Mira depends directly on 1.0.12. SurrealDB pulls 0.26.11 through `tokio-tungstenite` 0.29.0. That compatibility crate re-exports the v1 roots. A network-disabled Docker scratch build using the demo ignore rules and notice COPY instruction produced a byte-identical file at `/demo/notices/CDLA-Permissive-2.0.txt`.

In a network-disabled Linux ARM64 container with cargo-deny 0.22.2 and RustSec `d1dd20e`, `python3 -B scripts/private_deny.py --offline` passed all four checks. `cargo deny --locked --offline check all` exited 4 with only the ten unpublished Mira packages. In disposable copies, changing the SDK clarification hash or the permitted SDK version restored the 4.0.1 failure. Moving the CDLA exception to 1.0.11 caused the private check to reject 1.0.12.

The `tokio-tungstenite-wasm` 0.9.0 manifest supplies a license file without an SPDX field. The locked archive and local extraction contain the same MIT text, SHA-256 `302cab6fde36468c2f57845375d54dac088c374686b4447d78ff8bcf1379ec83`. The [clarification](../../deny.toml) matches only that version and scanner hash `0x5c83871f`. Changing the hash in a temporary policy reproduced the missing-field warning. MIT was already allowed.

The 27 duplicate-version warnings remain visible. Several parents require incompatible versions, including the WebSocket dependency above. The two `geo` versions come from `revision` and `surrealdb-protocol`. Consolidating on 0.32 would downgrade the latter's resolved dependency from 0.34. Review compatibility and advisories with the next SDK update.

## Vet decisions

The owner approved selected `safe-to-deploy` records from the two pinned snapshots. The [locked selection](../../supply-chain/imports.lock) contains 23 full audits and 29 deltas. Independent review matched all 52 records to their upstream versions and criteria, 24 from Google and 28 from Mozilla. The lock retains the deployment criterion and version or delta. See the linked snapshots for attribution, rationale and other criteria. No local certifications, exemptions, publisher grants or wildcard audits were added.

| Explicit evidence considered | Covered versions | Still missing |
|---|---:|---:|
| Before imports | 0 | 378 |
| [Mozilla snapshot](https://github.com/mozilla/supply-chain/blob/5dae66f53e31a4e62457f207014a52a9edda5a52/audits.toml) | 12 | 366 |
| [Google snapshot](https://github.com/google/supply-chain/blob/640a51eb32e2f47d7ee8017a128485f7e1ce6780/audits.toml) | 8 | 370 |
| Approved selection | 23 | 355 |

For each snapshot, we checked for violation records and found none. We modeled only explicit `safe-to-deploy` full-version and delta entries for locked package names. We excluded wildcard audits, publisher trust, custom criteria and `safe-to-run` alone. We ran `cargo vet fmt` and `cargo vet --locked` offline in each temporary copy. Three versions required chaining evidence across both sources — `foldhash` 0.2.0, `quote` 1.0.47 and `tinyvec` 1.13.3. The selected chain for `synstructure` 0.13.2 also uses both sources, although a single-source path exists. A live import with different criteria or newer records can yield different counts.

The approved store reproduced the combined result with cargo-vet 0.10.2. `cargo vet --locked` exited 255 with 355 missing reviews. `cargo vet fmt` produced no diff. An intentional change to a temporary import lock failed checksum verification. Follow the [refresh procedure](../04-security.md#reproducible-supply-chain-checks) before changing either pin or the selection.

## Staged review

The dependency reviewer tracks the 355 missing deployment reviews in two groups. `cargo metadata --format-version 1 --locked --offline --all-features` identified 25 direct external package versions, 52 with build scripts and 25 with proc macros. These groups overlap. Six of the 95 distinct versions have imported coverage — `base64`, `hex`, `flatbuffers`, `num-traits`, `quinn-udp` and `quote`. Review the **89 remaining priority versions** first, including all 25 proc macros. Track the other **266 transitive versions** separately and promote newly discovered sensitive paths. Recount on lockfile changes.

### First pass on 2026-12-18

We compared the eight archives below to their lockfile SHA-256 values and checked the extracted Rust files and normalized manifests against the archive contents. The following observations scope further review. They do not certify whole crates.

| Package versions | Entry points and remaining work |
|---|---|
| `quote` 1.0.47, `flatbuffers` 25.12.19, `num-traits` 0.2.19, `quinn-udp` 0.5.16 | Inspected the four imported build scripts. They query the configured compiler version, detect nightly through rustc_version, compile a floating-point capability probe through autocfg, or declare platform aliases, respectively. Recheck tool invocation and generated configuration on updates. |
| `serde_derive` 1.0.230 | Traced the Serialize and Deserialize proc macros through parsing and expansion in `src/lib.rs`. Next review attribute handling and generated code, including the `syn` and token-generation boundary. |
| `aws-lc-rs` 1.19.0 and `aws-lc-sys` 0.47.0 | Inspected the wrapper build script and native builder entry path. The graph selects the non-FIPS sys crate. Build environment flags influence test APIs, compiler choice and binding generation. Review target-specific native code, generated bindings, tool provenance and FFI before certification. |
| `rustls` 0.23.47 | The combined graph enables both ring and AWS-LC. [Server TLS](../../crates/mira/src/server/tls.rs) and [ACME](../../crates/mira/src/server/acme/client.rs) explicitly select AWS-LC. Next check provider selection in transitive clients and review verification paths. [JWT verification](../../examples/auth/jwt/token.rs) also uses AWS-LC directly for HMAC. |

Retain isolated builds without credentials. For each open version, review the exact source or a delta from accepted evidence, including unsafe operations, build-time behavior and relevant target features. Record supported criteria and reviewer evidence before counting a version as covered. Repeat the locked vet check after each batch.
