# Infinity: preferred external runtime

## Decision

Use the upstream Infinity runtime as an optional external dependency through a Mira adapter, subject to technical and security validation. Do not copy its source into the framework as a new independently maintained implementation. A reviewed vendor snapshot for offline builds is acceptable; it is still an external dependency.

The project describes an event-driven execution model with persisted continuation/state and suspension around tool calls. The official Hydro and AWS documentation identifies AWS and UC Berkeley involvement. This is a positive institutional signal, not a support guarantee or proof of production readiness. No Infinity benchmark, source audit or integration test has been run for this archive.

## Evaluation spike

1. Pin a release or commit, verify license, actual crate names and feature flags. Examine direct/transitive dependencies and build scripts.
2. Embed the runtime in an isolated Rust test harness. Use a deterministic fake provider and tool; avoid paid APIs and AWS credentials. Demonstrate local execution without mandatory cloud infrastructure. Record any external requirements.
3. Determine what the runtime actually guarantees for persistence, queues, event ordering, deduplication, concurrency, cancellation, agent hierarchy, tool delivery and state versioning. Separate documented guarantees from observed behavior.
4. Kill/restart the process around tool calls and state transitions. Check replay and recovery; determine how idempotency works and where Mira must enforce it.
5. Verify isolation of agents, tool authorization, approvals and token/cost limits. Test denial paths and timeout propagation. Identify how provider usage metadata is exposed and how to enforce limits before dispatch.
6. Inspect adapter footprint and build profiles. Verify a no-AI build excludes the runtime and its dependencies. Record migration/export options and failure modes.
7. Document whether Infinity can run in-process and/or in a separate worker with the required semantics. Do not promise exactly-once execution or transparent state migration.

## Adapter contract (conceptual)

`start(definition, principal, input, budget) -> RunId`, `signal(run, event)`, `status(run)`, `cancel(run)`, `events(run, cursor)` and `approve(request, principal, decision)`. The names are illustrative; define real async Rust signatures after the spike. Keep Mira identifiers and policy types independent of Infinity. Use conformance tests with a mock adapter. Avoid building a second full runtime as a fallback unless needed.

## Exit criteria

A reviewed, pinned version; verified local execution; persisted recovery demo; tool policy and budget integration evidence; documented gaps, storage layout, migration implications and operator runbook. Owner approves the integration before production use. If mandatory capabilities cannot be achieved safely, defer AI integration rather than fake it.
