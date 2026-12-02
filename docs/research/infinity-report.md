# Infinity external runtime assessment

Date: 2026-12-02. Reviewed `infinity-agent-core-v0.2.0` at `97c2f06ea4715bd62577a0f25182aab88a54e76b`. The pinned checkout has Apache-2.0 `LICENSE.txt` and a `NOTICE` crediting Hydro contributors and AWS. GitHub reports the commit unsigned. Keep Infinity optional and external under [ADR 0002](../adr/0002-ai-runtime.md). [Pinned tree](https://github.com/hydro-project/infinity/tree/97c2f06ea4715bd62577a0f25182aab88a54e76b)

## Source observations

| Capability | Observed in the pin | Verification still needed |
|---|---|---|
| Local embedding | `system/builder.rs:331` exposes `AgentSystemBuilder::new_local` with conversation and state stores and an injected model. `system/local/launch.rs` exposes startup, thread attachment and shutdown. The provider protocol crate supplies a feature-gated mock model. | Run a no-cloud integration with a deterministic mock provider; check lifecycle and resource use. |
| Persistence | `traits.rs` separates `ConversationStore` and `StateStore`. `event_processor.rs:627` appends history before adding processed message IDs and discards errors from the latter. The supplied local stores are in-memory. | Demonstrate durable restart and receive-side deduplication through a SurrealDB-backed adapter. Persist enough definition metadata to reconstruct the model profile and allowed tools on restart. |
| Flow control | `system/local/sender.rs:36` uses an unbounded Tokio channel. `system/local/driver.rs` uses cancellation signals for in-flight steps. | Verify admission control, worker resource bounds, timeout propagation and cancellation with pending tool calls. |
| Tool boundary | `system/builder.rs` enables built-ins by default and exposes `without_builtin_tools`. Provider, tool, and RAP capabilities are separate extension surfaces. | Register only specific typed tools behind Mira policy and test budget reservation, decision expiry, replays, stale authorization and cancellation. |
| Operational storage | `infinity-daemon/src/session_store.rs` persists daemon session metadata via a file write. Daemon and sandbox profiles have additional build and infrastructure requirements. | Decide on an adapter deployment only after the core conformance checks. Record storage upgrade and export procedures. |

The upstream architecture describes yielding at tool calls and restoring state from stores. These are design claims. The source paths establish storage and tool extension points. Crash atomicity across store operations and external effects remains an integration question. [Runtime architecture](https://infinity.hydro.run/docs/infinity-runtime/architecture/) · [Local thread recovery](https://infinity.hydro.run/docs/infinity-runtime/agent-systems/running-locally/)

## Evidence and next gate

The isolated Linux ARM64 `infinity-local` consumer resolved, produced a dependency tree, and passed `cargo check --locked --offline`. It enabled the mock provider protocol. The research license check exited 0. RustSec reported maintenance warnings for `chrono`, `chrono-tz`, and `smartstring`. No Infinity run, local adapter, fault-injection check, or benchmark was executed in M0. The Axum+SurrealDB research graph contained no Infinity packages. A production no-AI graph check remains part of implementation. [Dependency inventory](dependency-inventory.md)

At M5, run with denied egress and a local fake provider and tool. Prove persistence before acknowledgement, recovery across tool boundaries, bounded backpressure, duplicate suppression, stale and unauthorized action denial, cancellation, and correct accounting. Store action identity and idempotency in Mira and define the failure behavior if either Infinity store operation fails. Keep local embedding without credentials as the starting profile. If required recovery or policy guarantees fail, defer the integration.
