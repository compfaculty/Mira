# ADR 0004 — SurrealDB-first clean baseline

Status: proposed. Date: 2026-12-02. Owner approval: pending.

## Context

The owner selected SurrealDB-first as the M0 direction. The first release should have one database for application models and framework state. The baseline audit compared Loco, Cot, official Laravel Rust, Reinhardt and a clean Axum approach. It tested the same synthetic storage workload on SurrealDB and PostgreSQL. [Baseline report](../research/baseline-report.md)

## Decision proposed

- Use an original Mira core on the reviewed Axum pin. Add only the module boundaries that the first reference app exercises. Reuse maintained middleware, data drivers, and security libraries.
- Adopt a separately deployed SurrealDB Community server with file-backed SurrealKV and a remote Rust client **subject to the adoption gates below**. Use one scoped deployment for data, sessions, admin audit, jobs, and workflows. Keep embedded and multi-node profiles outside the first release.
- Write typed models and explicit admin descriptors. Keep versioned SurrealQL migrations and isolated migration credentials. Apply Mira policy server-side and commit required audit records with mutations.
- Persist claims, attempts, leases, retries, workflow state, and idempotency records in SurrealDB. Use notification streams for UI and wake-ups when useful. Recovery is based on persisted state. Keep Infinity optional under [ADR 0002](0002-ai-runtime.md).

## Alternatives and consequences

Loco is the preferred import alternative. Its web hooks and CLI reduce initial work. Moving its persistence integration, session storage, generators and job execution onto SurrealDB would leave a larger fork to maintain. Cot and Reinhardt offer useful admin references. Laravel Rust offers durable queue and workflow patterns but would require a similarly deep persistence replacement.

Clean Axum with PostgreSQL is the fallback if the SurrealDB license, security, or operations decision is unacceptable. Select that fallback explicitly before building framework state. A split SurrealDB/PostgreSQL deployment would add operational and cross-store consistency costs and falls outside the chosen first-release scope.

## Security and distribution disposition

- Keep SurrealDB as the preferred default. The official v4.0.1 image remains outside the approval candidate. The local v4.0.1 rebuild passed offline compilation, the SurrealKV `Record` fixture, and the remote SDK smoke. The three previously open advisory IDs are absent from its patched lock and active ARM64 graph. That graph resolves `url 2.5.9` and `zstd-safe 7.4.1`/`8.2.0`, with `zstd 0.13.4` also fixing the adjacent context-reuse advisory. The verified artifact is a development build. [Patched-build evidence](../research/surrealdb-patched-build.md) · [Original-image dispositions](../research/surrealdb-adoption-review.md#the-17-rustsec-entries)
- Target private self-hosting for the owner's applications. The server, remote Rust SDK, and nine resolved SDK companions carry identical BSL 1.1 terms. Preserve the applicable license and notices. Review the linked SDK and other distribution obligations before an external release. Review the additional use grant before offering a hosted database service. [Distribution review](../research/surrealdb-adoption-review.md#bsl-11-and-mira-distribution)

## Adoption gates

1. Obtain owner approval for the framework and database baseline for private self-hosting. Record and honor applicable upstream terms. Defer selection of a Mira license and distribution review until an external release is proposed.
2. Prefer an official patched release when one is available. If the owner selects the local rebuild, review its delivery and maintenance, retain the patched lock and artifact digest, and validate a release-profile build. Keep the sanitizer denial and review residual server and SDK findings separately. The legacy-frame advisory excludes the read decoder used by Tonic. gRPC shares the WebSocket listener, so verify ingress separately where only WebSocket and operator routes are intended. [Patched-build evidence](../research/surrealdb-patched-build.md)
3. Carry the tested migration syntax and HTTP restore procedure into M1/M2. Keep access definitions and key rotation separate from logical data exports. Verify backup/restore into a separate instance and an upgrade from approved inputs before preview.
4. Verify release properties through subsequent milestones, including protected admin, scoped sessions, atomic audit, bounded and fenced claims, restart, and the optional AI graph. The M0 fixture and Rust SDK smoke provide evidence for evaluating the direction. See the [risk register](../research/risk-register.md) for open items.

M0 ends at the owner decision. The approved research work has produced evidence and this proposal. Framework implementation and source import remain behind the baseline gate.
