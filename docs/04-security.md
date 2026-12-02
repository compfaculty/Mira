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

## Application security defaults

TLS through vetted implementations or a trusted reverse proxy; validate forwarded headers only from configured proxies. Secure password hashing, session cookie flags, rotation, revocation, CSRF protection, explicit CORS policy, body limits, rate limiting, query parameterization, safe file paths, output escaping and generic production errors. Enforce policy server-side on each sensitive operation. Redact secrets and personal data in logs, traces and admin views. Prevent default credentials, open admin access and silent telemetry.

## AI security boundary

See execution spec. Models do not authorize actions. Explicit tool capabilities and approvals are enforced outside prompts. No automatic code execution, unrestricted credential access or network browsing. Tenant/principal boundaries apply to agent state, memory, tools and events. Test adversarial model output and untrusted tool responses. Keep sensitive content out of default diagnostics.

## Incident and release process

Treat suspected compromise as a blocking finding. Quarantine affected revision/artifact; preserve evidence; identify affected versions and rotate exposed credentials where appropriate. Restore from reviewed code, add regression tests, document mitigation and publish a new approved release. Do not silently delete evidence. Owner approves residual risks. No claim of production readiness without release gate evidence.
