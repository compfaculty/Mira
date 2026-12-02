# Baseline audit protocol (M0)

## Candidates

Audit Loco, Cot, official Laravel Rust and Reinhardt. Include a clean Axum-based implementation as a cost/control comparator, not an automatic winner. Add other candidates only if they materially improve the selection. Rocket is deferred; a changed maintenance picture alone does not make it a full application framework. Do not confuse Laravel Rust with unrelated similarly named projects.

## Evidence acquisition

For each candidate, verify the official repository and license at a pinned full commit SHA. Record retrieval date, tag, commit, license/NOTICE, submodules, LFS assets, release history, active maintainers and dependency graph. Clone outside Mira; inspect manifests, scripts and CI before building. Disable credential exposure and use a restricted throwaway environment; building Rust can execute build scripts and proc macros. Never run arbitrary installation scripts on the host.

## Compare on the same workload

Reference app: authenticated users and a generic `Record` model, schema migration, create/list/update/delete, search/pagination, protected admin, background job and mocked external provider. Evaluate SurrealDB as the default and PostgreSQL as the comparator. Use the same semantic requirements, fixture sizes and test environment. If a capability is missing, count the required integration or implementation work; do not silently omit it. Do not turn this into a production app.

## Scoring rubric (proposal)

| Dimension | Weight | Evidence |
|---|---:|---|
| Architecture and clear boundaries | 25 | Trace request, model, jobs and extension paths |
| Rust implementation quality | 20 | Errors, ownership, concurrency, public API, unsafe usage |
| Security and dependency exposure | 20 | Threat model, auth tests, build-time execution, advisories |
| Test quality and coverage | 15 | Actual tests, negative paths, measured coverage if available |
| Integrated functionality | 10 | Demonstrated features, not marketing |
| Extensibility and independent maintenance | 5 | Admin and runtime extension spike, patch surface |
| Dependency complexity | 5 | Resolved graphs and features, native dependencies |

Score each dimension 0-5 with a concrete rationale and evidence path. Mark unknowns instead of assigning a fabricated score; provide a score range or withhold ranking if a material unknown remains. Weighting is provisional. License incompatibility, unmitigated critical issues, or inability to build/review a candidate are blocking findings pending owner resolution. Popularity is context, not a score. Release frequency is secondary for an owned baseline, but update quality and maintainability still matter.

## Required inspections

- Trace HTTP request handling, error mapping, body limits, middleware, shutdown and streaming cleanup.
- Inspect auth/session implementation, CSRF, password storage, permissions, migration safety and ORM validation hooks.
- Map lifecycle hooks, macro expansion, CLI/templates, plugin points and the smallest viable admin integration.
- Inspect job queues, durability, transaction boundaries, retry/lease handling and scheduler behavior.
- Inspect Cargo feature graph, `unsafe`, `unwrap`/`expect`, panic paths, build.rs, proc macros, git dependencies, network access, telemetry and dynamic loading. Counts are triage signals, not proof of quality.
- Review CI and regression tests; run actual builds and tests only in approved isolated environment. Record commands, toolchain, exit code and failures.
- Assess release history, issues and advisories using dates and current evidence. Distinguish framework defects from transitive dependency vulnerabilities and reports from confirmed bugs.
- Check license compatibility, attribution obligations, trademarks and third-party code/assets. Verify proposed crate names separately.

## Outputs and gate

Produce baseline report, dependency inventory, risk register, feature-gap matrix, source provenance ledger, and ADR 0004. Recommend one baseline or clean implementation with a reasoned alternative. List what is unverified and why. Do not import any source until owner approval. Do not conflate Infinity evaluation with framework selection.
