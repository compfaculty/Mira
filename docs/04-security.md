# Security and supply-chain policy

## Threat model

Protect framework source, application data, credentials, build environment and agent capabilities from compromised dependencies/maintainers, malicious upstream changes, vulnerable code, untrusted HTTP input, unauthorized users, prompt injection and tool abuse. A local fork alone does not establish trust. AI review and advisory scanners cannot prove absence of backdoors.

## Dependency policy

Prefer maintained, widely reviewed, institutionally supported or otherwise independently verifiable libraries. Corporate backing is a useful signal, not a guarantee. Evaluate maintainer concentration, release integrity, license, security response, transitive exposure and replacement cost. Do not require monthly releases universally. Pin the reviewed baseline and lock resolved dependencies for executable builds. For library consumers, document supported version ranges and require application lockfiles; Mira cannot enforce downstream resolution by itself.

1. Verify source origin, release tag/commit, signatures when available, checksums and license. Record evidence; absent signature is a risk, not automatically a malicious artifact.
2. Review dependency graph and features (`cargo tree`, `cargo metadata`), native libraries, build scripts, proc macros, generated code, network/credential access, dynamic execution and `unsafe`. Review frontend assets and npm dependencies if introduced.
3. Scan known advisories with `cargo audit` and enforce policies with `cargo deny`; maintain `cargo vet` audit records for trust decisions. Use `cargo geiger` as a triage aid. Record tool versions and database date. Absence of advisories is not a clean bill of health.
4. Fetch approved inputs in a retrieval environment; isolate builds without secrets, host Docker socket, SSH agent or broad filesystem/network access. Vendor reviewed sources if helpful (`cargo vendor`) and configure Cargo accordingly. Verify `cargo build --locked --offline` or `--frozen` with an OS-level network restriction. Cargo flags alone do not sandbox build scripts.
5. Review every dependency update in a dedicated PR or commit; inspect diffs and changed transitive features. Run regression and conformance tests. Do not auto-merge security updates without verification. Document temporary exceptions with reason, owner and expiry.
6. Maintain SBOM, provenance manifest, license/NOTICE attribution, toolchain version and artifact hashes. Reproducible inputs are required; byte-for-byte reproducibility is a separate measured goal.

### Reproducible supply-chain checks

The [supply-chain workflow](../.github/workflows/supply-chain.yml) uses the workspace Rust toolchain and runs three independent jobs. A failing check leaves the other two running. To reproduce the checks from the repository root, install the pinned tools and run each command independently.

```sh
cargo install --locked cargo-audit --version 0.22.0
cargo install --locked cargo-deny --version 0.22.2
cargo install --locked cargo-vet --version 0.10.2
cargo audit --file Cargo.lock
uv run --project python --locked pytest python/tests/checks/test_private_deny.py
uv run --project python --locked --no-dev python3 -B -m python.mira_tools.checks.private_deny
sha256sum -c supply-chain/approved.sha256
cargo vet --locked
```

`cargo audit --file Cargo.lock` checks known advisories. Record the database revision and date with the result. On macOS, use `shasum -a 256 -c supply-chain/approved.sha256` for the checksum step.

**Private development.** The [checker](../python/mira_tools/checks/private_deny.py) validates names, manifest paths, workspace membership, local origin and disabled publication against the approved Mira packages. It rejects outside path dependencies and any external package that cargo-deny would classify as private. It passes the same locked, all-feature metadata to cargo-deny with a temporary private-license setting. All other checks stay active. Use `--offline` with prefetched crates and an up-to-date local advisory database.

**Release.** Run `cargo deny --locked check all` directly. It enforces workspace licensing. Keep publication blocked until the owner chooses a license and reviews redistribution of linked dependencies and images. [ADR 0004](adr/0004-baseline-selection.md) covers private use of the ten SDK versions in `deny.toml`. Recheck each archive and license file on upgrade. Keep the [CDLA agreement](../notices/CDLA-Permissive-2.0.txt) with shared trust data. Only the two reviewed `webpki-roots` versions have CDLA exceptions.

**Audit imports.** Use `cargo vet --locked` with the [reviewed store](../supply-chain/). An unlocked refresh can pull additional records from the same sources. For a proposed update, use a disposable copy, verify source revisions, inspect violations and review each full audit and delta chain. Compare the resulting import diff with the approved scope before updating `approved.sha256`. CI checks the digests to catch accidental changes. Publisher trust, wildcard imports and blanket exemptions are outside the approval. Keep all uncovered versions visible in the [staged review](research/supply-chain-review.md#staged-review).

Local path dependencies include the exact workspace package version. Update their version requirements alongside package version changes. See [M1-02](../plans/status.md#m1-supply-chain-checks) for unresolved policy findings.

### Non-AI dependency isolation

Run `uv run --project python --locked pytest python/tests/checks/test_check_non_ai_dependencies.py` and `uv run --project python --locked --no-dev python3 -B -m python.mira_tools.checks.check_non_ai_dependencies` from the repository root. The [checker](../python/mira_tools/checks/check_non_ai_dependencies.py) examines normal and build dependencies together in seven locked workspace graphs. It rejects known Infinity and RAP package names, empty graphs and malformed rows. Coverage is limited to the host target and selected features. Dev dependencies and the separate Infinity experiment are outside these checks.

## Application security defaults

TLS through vetted implementations or a trusted reverse proxy; validate forwarded headers only from configured proxies. Secure password hashing, session cookie flags, rotation, revocation, CSRF protection, explicit CORS policy, body limits, rate limiting, query parameterization, safe file paths, output escaping and generic production errors. Enforce policy server-side on each sensitive operation. Redact secrets and personal data in logs, traces and admin views. Prevent default credentials, open admin access and silent telemetry.

## AI security boundary

See execution spec. Models do not authorize actions. Explicit tool capabilities and approvals are enforced outside prompts. No automatic code execution, unrestricted credential access or network browsing. Tenant/principal boundaries apply to agent state, memory, tools and events. Test adversarial model output and untrusted tool responses. Keep sensitive content out of default diagnostics.

## Incident and release process

Treat suspected compromise as a blocking finding. Quarantine affected revision/artifact; preserve evidence; identify affected versions and rotate exposed credentials where appropriate. Restore from reviewed code, add regression tests, document mitigation and publish a new approved release. Do not silently delete evidence. Owner approves residual risks. No claim of production readiness without release gate evidence.
