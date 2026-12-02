# Quality, CI and measurement

## Test layers

- Unit and property tests for pure logic, metadata, validation, state transitions and policy decisions.
- Integration tests against the selected production database using disposable services. Test durability on persistent storage and cover migrations, rollback, concurrency, idempotency, and auth denial. Declare the database profile for each check.
- HTTP end-to-end tests for generated reference app, admin and auth. Use synthetic data. Include disconnects, request limits, slow clients and graceful shutdown.
- Runtime conformance tests against mock provider/adapter and pinned Infinity. Fault-injection tests for restart, duplicate deliveries, cancellation and external effects.
- Fuzz parsers and state/metadata boundaries where useful; use Miri for applicable unsafe-sensitive code and sanitizers where supported. None is a substitute for review.
- Compile/documentation tests for public examples and generators. Check optional feature profiles and feature leakage.

## CI stages (after baseline selection)

1. Validate pinned toolchain, manifests, formatting, Clippy and documentation.
2. Test default, minimal and supported feature combinations. Include Linux as initial production target; test Windows and macOS developer workflows as supported by dependencies. Do not promise platform support until measured.
3. Integration and conformance tests with disposable credentials and network policy.
4. Dependency advisories, license policy, vet records, SBOM, secret scanning. Use trusted CI actions pinned to reviewed revisions; no unreviewed PR code with write tokens or secrets.
5. Scheduled heavier fuzz/stress runs and benchmark tracking. A release job requires explicit approval and documented artifacts. Do not publish from untrusted PR context.

## Performance and developer productivity

Use the same generic reference workload for Mira, bare Axum and chosen baseline. Record commit/toolchain, machine/OS, DB, concurrency, request mix, warmup, run duration and repeat count. Report throughput, error rate, p50/p95/p99 latency, memory, CPU, build time and binary size. Test load and slow-client streaming separately. Avoid comparing different semantics or counting failed requests as successful throughput.

Measure scaffolding-to-working-service time, handwritten infrastructure LOC, number of failed agent iterations, actual token usage when available, and maintenance effort. Keep generated code and imported code separate from handwritten LOC. Use same model, effort and task requirements for comparative AI experiments; report measurement gaps. No assumed 50% or other token savings.

## Release gate

A release has a pinned source revision, tested migration path, dependency inventory with license records, threat-model findings, passing required checks, known limitations and owner approval. Complete distribution licensing review before an external release. No unresolved critical/high security issue without explicit documented risk decision; critical exposed defects block release. A preview is not production-ready. Declare production suitability only for tested profiles and workloads; document operational recovery and backups.
