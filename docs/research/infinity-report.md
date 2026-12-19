# Infinity external runtime assessment

Date: 2026-12-02. Reviewed `infinity-agent-core-v0.2.0` at `97c2f06ea4715bd62577a0f25182aab88a54e76b`. The pinned checkout has Apache-2.0 `LICENSE.txt` and a `NOTICE` crediting Hydro contributors and AWS. GitHub reports the commit unsigned. Keep Infinity optional and external under [ADR 0002](../adr/0002-ai-runtime.md). [Pinned tree](https://github.com/hydro-project/infinity/tree/97c2f06ea4715bd62577a0f25182aab88a54e76b)

## Source observations

| Capability | Observed in the pin | Verification still needed |
|---|---|---|
| Local embedding | `system/builder.rs:331` exposes `AgentSystemBuilder::new_local` with conversation and state stores and an injected model. `system/local/launch.rs` exposes startup, thread attachment and shutdown. The provider protocol crate supplies a feature-gated mock model. | Run a no-cloud integration with a deterministic mock provider; check lifecycle and resource use. |
| Persistence | `traits.rs` separates `ConversationStore` and `StateStore`. `event_processor.rs:627` appends history before adding processed message IDs and discards errors from the latter. The supplied local stores are in-memory. | Demonstrate durable restart and receive-side deduplication through a SurrealDB-backed adapter. Persist enough definition metadata to reconstruct the model profile and allowed tools on restart. |
| Flow control | `system/local/sender.rs:36` uses an unbounded Tokio channel. `system/local/driver.rs` uses cancellation signals for in-flight steps. | [Host submissions](#m5-02-bounded-host-inputs) are bounded in the fixture. The [step driver](#m5-02-bounded-step-execution) bypasses resident queues for durable preparation and restoration. |
| Tool boundary | `system/builder.rs` enables built-ins by default and exposes `without_builtin_tools`. Provider, tool, and RAP capabilities are separate extension surfaces. | Register only specific typed tools behind Mira policy and test budget reservation, decision expiry, replays, stale authorization and cancellation. |
| Operational storage | `infinity-daemon/src/session_store.rs` persists daemon session metadata via a file write. Daemon and sandbox profiles have additional build and infrastructure requirements. | Decide on an adapter deployment only after the core conformance checks. Record storage upgrade and export procedures. |

The upstream architecture describes yielding at tool calls and restoring state from stores. These are design claims. The source paths establish storage and tool extension points. Crash atomicity across store operations and external effects remains an integration question. [Runtime architecture](https://infinity.hydro.run/docs/infinity-runtime/architecture/) · [Local thread recovery](https://infinity.hydro.run/docs/infinity-runtime/agent-systems/running-locally/)

## Evidence and next gate

The isolated Linux ARM64 `infinity-local` consumer resolved, produced a dependency tree, and passed `cargo check --locked --offline`. It enabled the mock provider protocol. The research license check exited 0. RustSec reported maintenance warnings for `chrono`, `chrono-tz`, and `smartstring`. No Infinity run, local adapter, fault-injection check, or benchmark was executed in M0. The Axum+SurrealDB research graph contained no Infinity packages. A production no-AI graph check remains part of implementation. [Dependency inventory](dependency-inventory.md)

The [isolated M5 probes](../../experiments/infinity-local/) use synthetic inputs and a mock provider. [Seven non-AI profiles](../../plans/status.md#m5-03-dependency-isolation) have passed local checks. Keep the runtime optional and provider types behind the [Mira boundary](../adr/0002-ai-runtime.md).

Before adoption, verify the pinned dependencies, storage format, migration and export paths, ordering, backpressure, recovery, authorization, cancellation and cost limits in the intended worker environment. Document operator recovery and test the adapter against the same contract as the mock. Defer production integration until these gates pass and the owner approves it.

## M5-01a local runtime probe

On 2026-12-16 the [standalone test workspace](../../experiments/infinity-local/tests/local.rs) ran Infinity in a Linux ARM64 container with egress disabled, no cloud credentials, the mock provider and built-in tools disabled. It registers one synthetic tool that doubles a byte. Its single-use grant, thread binding and result receipt belong to the test host. The model supplies only arguments and a correlation ID.

| Scenario | Observation |
|---|---|
| Exit while a tool result is pending | A child process synced one thread's metadata, messages, processed IDs and host receipt into a single JSON file and exited without shutting down the runtime. A fresh runtime reattached, accepted the saved result and continued the conversation. |
| Redelivery with the complete snapshot | Replaying the original input ID produced one copy of the input in the model request. Redelivering the result with a new delivery ID left one result in stored history. Infinity matches results against the pending tool call. |
| Missing processed ID | Removing only the input ID from the restored state produced **two copies of the user input** in the next model request. This simulates a partial write. It does not establish the frequency of real storage failures. |
| Dispatch denial | Wrong thread, permission revoked after schema exposure, extra arguments, byte overflow and exhausted tool budget each returned a generic failure and left the receipt unchanged. |
| Shutdown | The system closed the event channel while the mock model stream was pending. This covers system shutdown only. |

**Decision for the spike.** Keep the adapter experimental. A complete snapshot is sufficient for this controlled recovery. The two store calls in `event_processor.rs` can leave history ahead of processed IDs. The harness checkpoints after the synthetic action and cannot protect the interval between a real effect and recording its receipt. Its JSON file is a disposable fixture for a single thread with no compaction, children or subscriptions. It has no supported upgrade path. Discard it after the run.

[M5-01b](../../plans/status.md#m5-01b-durable-turns) verified atomic turn storage and recovery using synthetic checkpoints against the approved database fixture.

## M5-01c durable Infinity checkpoint

The [durable probe](../../experiments/infinity-local/tests/local/durable.rs) runs one root thread with the mock provider and one pending tool call. It captures Infinity's real thread information, messages and processed IDs. The host validates a versioned checkpoint of at most 64 KiB against the tenant, principal, thread, input, tool version, call ID and arguments. Authority comes from the fixture host. Stored history cannot issue grants.

The host admits one active runtime and queues one validated tool request. Additional starts fail immediately while the slot is held. Cancellation commits a denial before shutting down the waiting driver. A fresh session after restart found the cancelled turn revoked and no destination effect.

The successful case uses three hard database restarts with synchronous SurrealKV writes.

1. After reservation, the host restarts the database and authorizes the stored action. A synthetic destination commits the doubled byte under the scoped input key in a separate transaction.
2. After the effect and before acknowledgement, recovery refuses a second dispatch. An incorrect receipt leaves the turn dispatched. The host looks up the original result and validates it before committing completion.
3. After completion, repeating the receipt returns the existing record. A new Infinity runtime restores the pending call and consumes the result. Replaying the input and result leaves one copy of each.

The probe rejects missing IDs, altered arguments, a different scope, unsupported versions, duplicate messages, malformed history and inconsistent results. It covers a controlled runtime shutdown and hard database restarts. The synthetic destination shares the database. This does not establish recovery from an independent service outage, interrupt an already executing effect or bound every internal Infinity queue. The JSON format is test-only. Discard the fixture after each run. The durable fixture does not persist provider reservations or approvals.

## M5-01d provider budgets and approvals

The [budget probe](../../experiments/infinity-local/tests/local/policy.rs) wraps the pinned mock completion model. Infinity 0.2.0 can emit an asynchronous tool action before the final usage report. The wrapper therefore holds up to 16 text or tool chunks for at most two seconds. It releases the response to Infinity only after checking final usage. This deliberately delays streaming in the experiment.

- **Before dispatch**, the host sets an output ceiling of at most 128 tokens. It checks the 8,192-token context, eight-round limit and remaining token and credit balances. One synthetic input token equals one serialized request byte. Output uses UTF-8 text bytes or serialized tool-call bytes. Input costs one test credit per token and output costs two. These numbers describe the fixture only.
- **While pending**, one reservation covers all input and the maximum allowed output. A concurrent request cannot bypass that hold. Missing, malformed, inconsistent or excessive usage, cancellation and incomplete streams leave the entire amount reserved. The next call is denied. Never retry an unresolved provider invocation automatically.
- **After settlement**, only unused output capacity is returned. Repeating the same report for the host-assigned round has no additional effect. Conflicting or unknown reports fail.
- **Before a tool effect**, the [approval probe](../../experiments/infinity-local/tests/local/policy/approval.rs) checks a host-issued decision against tenant, principal, thread, tool, version, typed argument and nonce. Expiry is exclusive. Atomic consumption precedes the underlying tool's live permission check. The test drains the queue after the first call, then attempts a replay with a different provider ID. No second invocation reaches the queue.

### Decision and remaining limits

The local spike demonstrates a usable interception point for a bounded, single-thread mock run. The M5-01 fixtures separated restart recovery from in-memory policy and lost the ledger and nonce on restart. [M5-02](../../plans/status.md#m5-02-durable-policy) tested persistence separately. The controlled mock cannot establish real provider prices, token estimates, streaming behavior or cancellation of a remote effect.

The production adapter must bind approval consumption to the pending action atomically and reconcile ambiguous charges against trusted provider evidence. If usage is unavailable, keep the run blocked pending reconciliation. Never recreate a spent approval from model history. Owner approval and the dependency gates still apply.

### Reproduction

The four published Infinity and RAP 0.2.0 packages report the reviewed revision in their archive metadata. This is a provenance signal, not a signature. The experiment lockfile SHA-256 is `bff74a4d76aed793df5c83168fd1741cc478cc287333cdc067897e00cb6e4cf1`. M5-01d makes the existing `futures-util 0.3.34` pin a direct test dependency to read the mock stream. M5-02 uses the existing `uuid 1.29.3` v4 generator directly for fresh roots because the host now supplies the thread ID. Recovery reuses the trusted run ID. No registry package changed. On Linux ARM64 the default probe has 155 registry packages, 28 custom builds and 14 proc macros. With `durable` it has 310 registry packages, 42 custom builds and 21 proc macros. Native links include aws-lc-rs, aws-lc-sys and ring. The root workspace normal and build graph excludes Infinity and RAP. The [isolated supply-chain checks](supply-chain-review.md#local-verification-on-2026-12-19) cover advisories, sources, bans and licenses. The experiment remains outside the workspace vet store.

Run from the repository root. Fetch in a separate retrieval environment with a dedicated Cargo home. The following example uses an empty build directory and a cache containing only public registry inputs. Do not mount credentials or a Docker socket.

```sh
image=rust@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea
probe="$PWD/experiments/infinity-local"
cache=$(mktemp -d)
docker pull --platform linux/arm64 "$image"
CARGO_HOME="$cache" cargo fetch --locked --manifest-path "$probe/Cargo.toml" --target aarch64-unknown-linux-gnu
docker run --rm --pull never --platform linux/arm64 --network none \
  --cap-drop ALL --security-opt no-new-privileges --memory 5g --cpus 3 --pids-limit 384 \
  --mount "type=bind,source=$PWD/Cargo.toml,target=/source/Cargo.toml,readonly" \
  --mount "type=bind,source=$PWD/crates/mira-execution,target=/source/crates/mira-execution,readonly" \
  --mount "type=bind,source=$probe,target=/source/experiments/infinity-local,readonly" \
  --mount "type=bind,source=$cache/registry/cache,target=/cargo/registry/cache,readonly" \
  --mount "type=bind,source=$cache/registry/index,target=/cargo/registry/index,readonly" \
  --env CARGO_HOME=/cargo --env CARGO_TARGET_DIR=/tmp/target \
  --env RUSTUP_TOOLCHAIN=1.100.0-aarch64-unknown-linux-gnu \
  --workdir /source/experiments/infinity-local "$image" timeout 360 cargo test --offline --locked -j 3 --test local
```

Expect 24 passing tests, including twelve [input and observer tests](../../experiments/infinity-local/tests/local/inputs/tests.rs). The nested one-test run exits with code 42 by design. The parent verifies that exit before restoring the checkpoint. The Linux test uses GNU timeout. A failing recovery assertion blocks reliance on the corresponding runtime behavior.

For the durable probe, verify the [approved server digest](surrealdb-patched-build.md#optimized-release-verification) first. Add a read-only mount of that executable at `/fixtures/surreal` and `--env MIRA_EXECUTION_SURREAL_BINARY=/fixtures/surreal` to the same Docker invocation. Replace the command after the image with the following. Expect 33 passing tests followed by one explicitly selected live test. No host database or cloud credentials are required.

```sh
timeout 360 bash -ec '
  cargo test --locked --offline -j 3 --features durable --test local
  cargo test --locked --offline -j 3 --features durable --test local -- --ignored --exact durable::live_infinity_recovery
'
```

## M5-02 typed tools and cancellation

The [durable Infinity consumer](../../experiments/infinity-local/tests/local/durable.rs) now uses Mira's [typed tool adapter](../specs/execution.md#m5-02-typed-tools-and-cancellation) with one root thread, one synthetic model round and one approval-required tool. Infinity receives only the explicitly registered tool. The host validates the checkpoint and tool arguments before dispatch. The mock provider wrapper reserves the call before sending and buffers the response until complete usage is validated and settled. Token counts use serialized bytes and synthetic prices.

The live test verified successful typed completion, cancellation before approval, and interruption after the synthetic destination committed but before returning its result. Three database restarts preserved the cancellation, blocked repeat dispatch and allowed receipt reconciliation. Cancelling a separate provider stream left its full reservation in place and blocked another request. The same hold survived restart.

The fixture uses a trusted synthetic decision and a destination with a unique scoped key. The result does not establish remote cancellation, real model billing or general multi-turn recovery. Infinity remains a development dependency of the isolated consumer only.

## M5-02 restored provider accounting

The previous recovery helper constructed a fresh unmetered mock. A failing assertion showed that the tool-result and confirmation requests consumed zero durable calls. The [isolated model adapter](../../experiments/infinity-local/tests/local/policy/durable_model.rs) now covers all three requests for one root thread. The host selects stable round keys and supplies the expected final message. Model clones share one admission slot. A mismatched message consumes the slot without contacting the mock. At this stage the check correlated the next message only. The [request admission probe](#m5-02-request-admission) extends this to earlier messages and tool definitions. The trusted host still controls history validation, tools, model settings and scope.

The synthetic fixture allows three calls with 8,192 serialized bytes per request including reserved output, 24,576 total tokens and 49,152 total credits. The old single-call limits remain immutable on any previously initialized run. Use fresh synthetic runs for this test. The experiment verifies the original tool call, a restored tool result and a subsequent user message against the same budget. It checks exact cumulative charges and a single destination effect.

After the fourth database restart, both restored call keys returned existing reservations. A new key failed the call limit. None of the three attempts reached the provider. This iteration retained only usage. The [next recovery test](#m5-02-settled-response-recovery) addresses the gap before the next checkpoint.

## M5-02 settled response recovery

The [live fixture](../../experiments/infinity-local/tests/local/durable.rs) discarded the in-memory turn after provider settlement and stopped the driver before writing any turn. With the accounting-only adapter the reservation prevented another send and the test timed out waiting for the missing tool call. The updated adapter binds the full normalized synthetic request before dispatch. It commits the validated stream and usage together before Infinity receives any chunks.

After a hard database restart the host supplied only the trusted scope, original input and fixed fixture configuration. A fresh Infinity thread used a [replay model](../../experiments/infinity-local/tests/local/policy/durable_model.rs) with no provider handle. It checked the request bytes, response version, chunk limits, final usage and recorded charge before releasing output. The host validated and persisted the reconstructed checkpoint for approval. The budget did not change and the destination had no effect before approval.

Five database restarts covered the lost checkpoint, its recovery, the interrupted destination commit, receipt reconciliation and the two later settled text responses. Ordinary model admission still denied repeats. Altering earlier history without changing its serialized length failed replay. The test models loss of worker memory by dropping the turn and shutting down the driver. It does not establish general recovery for arbitrary Infinity configurations or provider outcomes lost before settlement.

## M5-02 provider reconciliation

The [lost-stream fixture](../../experiments/infinity-local/tests/local/policy/reconciliation.rs) models a provider that committed its final result before the consumer received the final usage chunk. The provider saved a bounded receipt under tenant, principal, run, call and profile in a separate database on the same synthetic SurrealDB server. It sent a partial text chunk and dropped the stream. Both the original key and a fresh key failed admission without another mock request.

After a hard database restart, the baseline retained the full hold despite the receipt. The updated host used a database-scoped viewer to read it. An attempted update returned no writes and an independent owner read confirmed unchanged usage. The adapter verified identity, normalized request bytes, response format, final usage and synthetic charges. Mira retained the completed response and refunded two unused output tokens and four credits. The call count stayed unchanged. After another restart the store skipped the lookup and the replay model returned the saved text and final usage without a generation handle.

This tests independent commit ordering and database permissions under one fixture administrator. It does not establish authenticity for an external service. A real adapter needs a trusted source of final evidence correlated with the original scoped identity. When no such source exists, retain the hold and require reconciliation outside generation.

## M5-02 request admission

The previous one-shot slot checked only the final message. Inserting an earlier message while keeping the expected final input passed admission. This happened before the first reservation, when no saved request binding existed to catch the change.

The [host](../../experiments/infinity-local/tests/local.rs) now derives the restored conversation from the checked snapshot and destination receipt. The synthetic host also knows the exact assistant text it supplied before the confirmation round. The [adapter](../../experiments/infinity-local/tests/local/policy/durable_model.rs) compares all messages in order and the complete definition of the registered double tool. The direct accounting probes expect no tools. Empty or oversized expected histories cannot occupy a slot.

The live test uses a separate run with no budget row. It changes an earlier input without changing its size, reorders messages, changes each of the tool name, description and schema, removes the tool and duplicates it. Each mismatch consumes the shared slot. A clone cannot reuse it with the original request. The provider queue stays empty and the budget row stays absent. A separate replay test deliberately admits a changed history locally to verify that durable byte matching still rejects it.

This is a fixed root-thread experiment. The [next probe](#m5-02-first-use-system-prompt) checks the preamble before the first reservation. Production integration needs an independently approved prompt profile and verified prior responses for variable conversations. Tool approval, provider accounting and restart checks remain separate controls.

## M5-02 first-use system prompt

The request admission regression accepted a missing preamble before any provider binding existed. The [isolated adapter](../../experiments/infinity-local/tests/local/policy/durable_model.rs) now requires the exact default prompt and root-thread suffix on every durable Infinity round, including reconstruction after restart. Direct mock probes require no preamble, so even an empty string fails. Both policies consume the shared slot on a mismatch.

The cached crates.io archive for `infinity-agent-core 0.2.0` matched its locked SHA-256 `135c2d83fc9742db04222f9c87fb02f98601b17f40e9390cd808b4dd8b43dcb9`. The 2,648 bytes of `src/default_prompt.md` in that archive hashed to `2116f00015b024c708675c86f731fa387ba5844d0b324944517e2e88b3ac37a7`. Recheck the package checksum against the experiment lock before inspecting a candidate archive. For the current version, verify the base bytes locally with the following commands.

```sh
shasum -a 256 "$archive"
tar -xOf "$archive" infinity-agent-core-0.2.0/src/default_prompt.md | shasum -a 256
```

Set `archive` to the cached crate file. Review the prompt contents and the formatter in `src/event_processor.rs` on upgrades. Never refresh the digest automatically. The upstream coding prompt describes capabilities absent from this mock. Matching it establishes fixture compatibility only. Production use still needs an approved application prompt, tool policy and runtime dependency review.

The durable feature now depends directly on the already locked `sha2 0.10.9`. The archive matched the locked checksum. The only lock change is the root package dependency edge. Comparing unique package, version and feature sets for Linux ARM64 before and after showed no changes in either experiment profile. The framework workspace remains independent.

## M5-02 trusted provider prompt

The live first-round assertion failed because the mock provider received Infinity's general coding instructions. The [host policy](../../experiments/infinity-local/tests/local/policy/prompt.rs) now verifies the pinned inbound preamble and replaces it with a fixed template for the synthetic double tool. The [shared preparation path](../../experiments/infinity-local/tests/local/policy/durable_model.rs) binds the outbound bytes and `offline-double-v1` profile to the reservation and repeats the transformation on replay. See the [compatibility rules](../specs/execution.md#trusted-provider-prompt).

Run `cargo test --locked --offline --features durable --test local durable_model::prompt` in the [isolated fixture](#reproduction). Three tests cover instructions embedded in user and tool data, forged or duplicated preambles, invisible characters, altered line endings, and an oversized runtime input that would fit after replacement. The unchanged message roles and fixed outbound prompt establish data separation. A mock cannot establish whether a real model follows instructions.

The live restart test compared the initial and restored provider preambles, charged the actual outbound sizes and rejected changed profiles and same-length prompt edits. Requests with injected parameters, output-cap overrides or altered preambles spent admission without creating a budget row or reaching the mock. The recorder initially rejected oversized input before consuming admission. It now captures only successful calls in two bounded slots. A separate receipt regression exposed a prompt on a prompt-free profile despite matching usage. The verifier now rejects that receipt before settlement.

## M5-02 bounded host inputs

With the provider stalled, the pinned local handle accepted a second user message. The active-system semaphore did not limit submissions inside that system. The [host gate](../../experiments/infinity-local/tests/local/inputs.rs) controls durable preparation and shared restoration. There is no waiting queue in the gate. The two-batch lifetime cap matches the recovery workload. It remains in force even if a stale event appears, because Infinity 0.2.0 completion events carry no input ID.

During restoration the host replays the checkpointed user input before the verified tool result, then repeats that result before the confirmation question. Both pairs pass envelope validation before the host grants a model slot. The host supplies the duplicate from known state. The gate cannot prove a delivery will be skipped. The durable request check independently verifies the expected conversation. A missing input ID remains a separate negative test.

The stalled-provider test offers 64 extra submissions. All return busy before the admission callback. The following accepted request contains only the first exchange and the new question. The test then checks lifetime exhaustion and shutdown. Other cases cover malformed envelopes, cancellation of a pending wait and a duplicate-only round with no completion. See the [recovery rules](../specs/execution.md#bounded-host-input-admission).

## M5-02 bounded step execution

In the pinned resident driver, a stalled observer retained 67 events for one user message and 64 mock text chunks. The local router creates unbounded channels for input, per-thread work, subscriptions and lifecycle events. Wrapping the receiving end would still allow those queues to grow.

The [step driver](../../experiments/infinity-local/tests/local/inputs.rs) uses Infinity's public `AgentSystem::step` API for durable preparation and shared restoration. It submits one validated batch and installs no resident router. The mock host rejects all loopback traffic. A denied tool caused an attempted fallback result and closed the handle without a second provider request or a receipt. The stalled observer retained one payload-free completion marker. Duplicate or foreign completions, cancellation, shutdown, timeout and a skipped duplicate all closed admission.

The first version accepted a fatal mock provider error because Infinity emits `Info` followed by `CompletionFinished` and returns `Completed`. The observer now treats any diagnostic as a failure without parsing its text. The driver checks the observer after every poll, including when the runtime yields before a delayed retry. Fatal, transient and throttled errors closed admission without another mock request. A context overflow on a single tool result triggered an immediate second mock request with a placeholder in the same poll. The overflow regression observed no placeholder request after the fix.

### Host-bound model admission

Resolving the same model twice previously created two invocation slots. The upstream single-model provider also accepted a different model ID. Both cases reached the mock in failing regression tests. The host now owns one atomic attempt during each admitted step. Resolved providers hold weak references to that attempt, and the adapter consumes it before forwarding a request. Repeated resolutions share the attempt. A wrong model or root consumes it without dispatch. A provider retained from a finished step cannot use a fresh step's admission. The [tests](../../experiments/infinity-local/tests/local/inputs/tests.rs) also check that a fresh step can send once. Durable provider admission independently checks the request and budget.

These [limits](../specs/execution.md#bounded-internal-and-observer-queues) apply to the single-root fixture. The older resident-driver probes still exercise upstream behavior, including the checkpoint producer used for cross-driver recovery. The experiment does not bound upstream resident channels or authorize subscriptions, child delegation or production use.
