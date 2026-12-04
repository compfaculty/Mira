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

- Keep SurrealDB as the preferred default. The official v4.0.1 image remains outside the approval candidate. The local patched v4.0.1 ARM64 release build passed the SurrealKV `Record` fixture, remote SDK smoke, compressed gRPC request, and independent restore. The three previously open advisory IDs remain absent from its locked graph. Use the verified optimized artifact as the private self-hosting candidate. The build uses 16 codegen units and disables cross-crate LTO after the upstream fat-LTO attempt was killed. [Release verification and artifact digest](../research/surrealdb-patched-build.md#optimized-release-verification) · [Original-image dispositions](../research/surrealdb-adoption-review.md#the-17-rustsec-entries)
- Target private self-hosting for the owner's applications. The server, remote Rust SDK, and nine resolved SDK companions carry identical BSL 1.1 terms. Preserve the applicable license and notices. Review the linked SDK and other distribution obligations before an external release. Review the additional use grant before offering a hosted database service. [Distribution review](../research/surrealdb-adoption-review.md#bsl-11-and-mira-distribution)
- Treat the server's remaining HTML sanitizer advisory as conditional on the capability denial and escaped rendering in Mira. The SDK graph has no vulnerability matches in the pinned RustSec scan. The affected `heapless` and `rustix` operations are outside the reviewed call paths or require a panic condition absent from the reviewed types. Retain these findings and the maintenance warnings in dependency monitoring. [Residual triage](../research/surrealdb-patched-build.md#residual-server-and-sdk-triage)

## Adoption gates

1. Obtain owner approval for the framework and database baseline for private self-hosting. Record and honor applicable upstream terms. Defer selection of a Mira license and distribution review until an external release is proposed.
2. Prefer an official patched release when one is available. If the owner selects the verified local optimized build, approve its delivery and maintenance and retain the patched lock and exact artifact digest. Keep the sanitizer denial and version-scoped residual dispositions. Check ingress for the intended WebSocket RPC and operator routes before deployment because gRPC shares the listener. [Patched-build evidence](../research/surrealdb-patched-build.md)
3. Carry the tested migration syntax and HTTP restore procedure into M1/M2. Keep access definitions and key rotation separate from logical data exports. Verify backup/restore into a separate instance and an upgrade from approved inputs before preview.
4. Verify release properties through subsequent milestones, including protected admin, scoped sessions, atomic audit, bounded and fenced claims, restart, and the optional AI graph. The M0 fixture and Rust SDK smoke provide evidence for evaluating the direction. See the [risk register](../research/risk-register.md) for open items.

M0 ends at the owner decision. The approved research work has produced evidence and this proposal. Framework implementation and source import remain behind the baseline gate.
