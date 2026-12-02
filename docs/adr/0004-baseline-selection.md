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

- Of 17 RustSec matches in the tested server artifact, one is excluded on ARM64, 13 depend on the deployment controls, and three remain open. The sandbox verified MCP, HTML sanitizer, and Surrealism denials while the `Record` workload still passed. The priority finding is legacy zstd decompression. The pinned server accepts zstd on gRPC using the same listener and RPC capability as WebSocket. Its published dependency path enables legacy support. The other open findings concern seekable zstd and transitive `Url::origin()` reachability. [Per-advisory findings](../research/surrealdb-adoption-review.md#the-17-rustsec-entries)
- Recommend a self-hosted application distribution. Publish original Mira source under the owner's chosen terms and direct operators to a reviewed upstream server digest. The server, remote Rust SDK, and nine resolved SDK companions carry identical BSL 1.1 terms. Separating the server still leaves BSL code in Mira binaries through the SDK. Get licensing approval and preserve the license and notices before shipping binary or image distributions. Hosted offerings that let third parties manage schemas or tables require a specific license decision. [Distribution review](../research/surrealdb-adoption-review.md#bsl-11-and-mira-distribution)

## Adoption gates

1. Obtain owner approval for the framework and database baseline, the dependency licenses, and the self-hosted distribution boundary. Confirm linked SDK obligations before releasing binaries. If the intended hosted product qualifies as a Database Service, obtain an appropriate license or return to the owner with the PostgreSQL fallback.
2. Keep the tested server pin blocked until the three open advisory findings have a validated fix or an evidence-backed disposition. Obtain a complete artifact Rust dependency inventory, verify the conditional controls for the chosen deployment, and review the SDK findings independently. Prefer a patched upstream artifact. Preserve reviewed locks, image digests, and upgrade evidence.
3. Carry the tested migration syntax and HTTP restore procedure into M1/M2. Keep access definitions and key rotation separate from logical data exports. Verify backup/restore into a separate instance and an upgrade from approved inputs before preview.
4. Verify release properties through subsequent milestones, including protected admin, scoped sessions, atomic audit, bounded and fenced claims, restart, and the optional AI graph. The M0 fixture and Rust SDK smoke provide evidence for evaluating the direction. See the [risk register](../research/risk-register.md) for open items.

M0 ends at the owner decision. The approved research work has produced evidence and this proposal. Framework implementation and source import remain behind the baseline gate.
