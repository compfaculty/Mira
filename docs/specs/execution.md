# Execution, workflows and AI agents

## Execution classes

HTTP handlers are short-lived request operations. Jobs are deterministic background tasks. Workflows coordinate persisted steps, waits and external events. Agents make bounded, nondeterministic model-driven decisions and use explicitly registered tools. Ordinary CRUD, calculations, access checks and transactions remain deterministic code.

## M4-01a job contract

`mira-execution` provides the state machine, a storage interface, and a Tokio worker. Applications explicitly register a `JobDefinition` and its typed `Job` handler. A job name is 1–64 bytes and starts with a lowercase ASCII letter. Subsequent characters can be lowercase ASCII letters, digits, dots, hyphens or underscores. Each version is a positive integer. Duplicate name/version pairs are rejected. Enqueue requires a registered definition, and a worker only asks the store to claim versions it supports. The registered decoder validates the bounded payload before the handler runs. Malformed input fails permanently. The per-definition payload limit is at most 1 MiB. The handler returns success, a retryable error, or a permanent error. Applications can stage results in the outbox or persist them in domain storage. Job completion records the outcome status.

The store persists the version and policy snapshot from enqueue. Publish a new job version when changing the meaning of accepted input or effects. Preserve old handlers while their versions still have runnable jobs.

### State transitions and attempt ownership

```mermaid
stateDiagram-v2
    [*] --> Queued
    Queued --> Running: claim
    RetryScheduled --> Running: claim when due
    Running --> RetryScheduled: retry or expiry with budget
    Running --> Failed: permanent failure or exhausted budget
    Running --> Succeeded: complete
    Queued --> Cancelled: request cancel
    RetryScheduled --> Cancelled: request cancel
    Running --> CancelRequested: request cancel
    CancelRequested --> Cancelled: cancel or expiry
    Failed --> Queued: authorized redrive and audit
```

- The store claims at most one eligible record atomically. It changes the state to `Running`, increments the lifetime attempt (first claim is 1), and sets the lease expiry and hard execution deadline. The job ID stays unique within its store for its lifetime, and the attempt never wraps or resets. Each adapter must acquire ownership and verify guarded updates with transactional locking or conditional writes. Resolve write conflicts with bounded retries. Evaluate the predicates in the transaction that commits the guarded write.
- The store evaluates expiry against its own time. Its clock rules must prevent a backward jump from making an expired fence live again. The lease is expired at the lease expiry or hard deadline, whichever comes first. Every heartbeat, completion, retry, failure, cancellation settlement, and effect insert verifies the job ID, lifetime attempt, active state, and unexpired lease. An invalid fence returns `StaleAttempt` and changes nothing. Use each fence within its originating store and keep worker/store operations behind the application's authorization boundary.
- A heartbeat renews a `Running` lease through at most the hard deadline. An eligible `CancelRequested` heartbeat reports the request and the time remaining on the existing lease. A live matching attempt in `CancelRequested` receives `CancelRequested` from completion, retry, failure, and effect insertion. The worker can settle it with `cancel`. If success commits first, the subsequent cancellation request is rejected. If a running cancellation request commits first, it wins over subsequent worker settlement. Terminal states reject cancellation requests.
- Expiry recovery moves `Running` into `RetryScheduled` with the configured backoff if budget remains, or into `Failed` with a lease-expired reason if the budget is exhausted. An expired `CancelRequested` becomes `Cancelled` regardless of budget. Recovery and retry scheduling leave the lifetime attempt unchanged until the next claim.
- Each retry budget includes the initial claim. The delay doubles by attempt within that budget, adds deterministic bounded jitter keyed by the configured seed, job ID and lifetime attempt, and stays within the configured cap. Retry delays and execution deadlines are capped at seven days. Heartbeat intervals must be positive and shorter than the lease, and the lease must fit within the execution deadline.
- `Succeeded` and `Cancelled` are immutable. `Failed` is a dead letter. Redrive accepts an authorization produced by the configured `RedrivePolicy` for a trusted actor, reason, and failed job snapshot. The adapter compares the snapshot to the current failed attempt and atomically appends the audit event with the requeue. The new budget permits the configured number of additional claims and restarts the backoff progression. The lifetime attempt and deduplication records continue across redrives. A stale authorization or an overflowing attempt budget is rejected.

### Delivery and effects

Delivery is **at least once** under recovery. A worker may lose its lease or the acknowledgement of a write after application code has already run. Reconcile ambiguous results against persisted state. Cancellation preserves committed outbox entries and cannot undo an external effect.

An optional enqueue idempotency key scopes a request to its versioned job key within the store. The same key and identical payload bytes return the existing job ID, including after terminal settlement. Reusing the key for different bytes returns an idempotency conflict. Callers sharing a store must include their authorized tenant scope in enqueue keys. The adapter must retain uniqueness for the lifecycle in which duplicated requests can be accepted.

For durable effects, use a deterministic `EffectIdempotencyKey` for each logical effect within a job. `JobStore::stage_effect` checks the live `Running` fence and inserts the outbox entry atomically, with uniqueness on job ID and effect key. Both effect keys and enqueue keys are 1–128 printable ASCII bytes without spaces. Outbox payloads are bounded to 1 MiB. Identical effect bytes deduplicate across attempts and redrives, while a different payload for the same key returns a conflict. Retain deduplication records after delivery. A publisher must preserve the full store namespace, job ID, and effect key in the destination idempotency key and reuse it when retrying ambiguous delivery. Use downstream idempotency, a transactional inbox, or reconciliation to address duplicate publication and nontransactional effects.

### Worker boundary

`run_one` claims at most one job, and `run_batch` performs a bounded polling round. Both recover expired leases before claiming and share the worker instance's concurrent claim-and-handler slots. The application controls the polling delay and shutdown. The worker checks the lease before dispatch, renews it while the handler runs, and signals cancellation through `JobContext`. The worker stops supervising the attempt when its confirmed lease window or a store call expires. Tokio drops cooperative handler futures when their attempts stop. Keep work in the handler future and bound blocking operations inside application code. Cancellation cannot preempt blocking or detached work.

Handler panics that unwind become explicit failures while the fence is live. A store error or timeout returns an error to the polling caller. A write with a lost acknowledgement can already have committed, and an unsettled claim is eligible for lease recovery. A later round uses stored state to decide what to do. The worker checks all settlement through the store. Once a lease is confirmed, heartbeat and settlement waits use the earlier of the store timeout and the confirmed lease expiry. Expiry wins ties and returns `StaleAttempt`. A shorter store timeout returns `StoreTimeout`. Neither timeout proves that a write rolled back.

### SurrealDB adapter

Enable the `mira-execution/surrealdb` feature to use `SurrealJobStore` with the workspace-pinned remote SDK and the approved SurrealDB server. Apply the versioned execution schema as an operator before starting workers. Pass an authenticated SDK session scoped to a dedicated application database. The adapter takes an independent copy of that session. The worker database principal is trusted across job, sequence, enqueue-key, outbox and redrive tables. Keep its credentials within the worker boundary. Redrive policy is applied by the trusted application before it passes the authorization to the store. [Execution schema](../../crates/mira-execution/migrations/0001_jobs.surql)

The adapter uses the Rust state machine to evaluate a persisted snapshot. Each write compares the snapshot's revision and commits the updated job and any outbox or audit insert in one server-side transaction. A fence-sensitive write checks the server clock in that transaction and checks expiry again before the server commits. The job-row revision also advances on effect staging, so a concurrently committed cancellation, settlement or reclaim invalidates the staged write. Conflict retries are limited to four attempts within the operation timeout. Recovery handles up to 32 leases per call, with one transaction per job. A failed batch can have already recovered earlier jobs.

Run the server with durable storage and a clock that does not step backward, including across restarts. A backward clock step between operations can make a wall-clock lease appear live again. Retain the job sequence together with the job, enqueue-key, outbox, and audit tables. Persisted enqueue-key rows carry the job ID. The outbox retains the original bytes for conflict checking after delivery. Applications provide the publisher and destination-side idempotency. This adapter and the in-memory fixture expose the same delivery contract.

## M4-02 durable workflows

A workflow is an immutable, versioned, linear plan of 1–32 steps. A step either runs a registered durable job or waits for a named event. The plan persists each job's version, input, and retry and lease policies. The aggregate job input limit is 1 MiB. Use a new workflow version and run ID for a changed plan. Starting the same run ID with the same plan returns the existing status. Reusing a run ID with different data returns an idempotency conflict. The run ID also correlates its event receipts and checkpoints.

Apply the workflow schema after the job schema. Use the same trusted, scoped SurrealDB database session as the job adapter. Applications authorize workflow operations, including reads and signals, against the run's scope before invoking the store. [Workflow schema](../../crates/mira-execution/migrations/0002_workflows.surql)

- A run starts ready at cursor 0. `advance` drives one transition for a known run. `advance_next` discovers one ready run or one whose current job has settled. The application controls polling and runs the normal job worker separately.
- When a job step starts, the store commits the job creation, ownership marker, and workflow cursor state together. The job uses the regular attempt-fenced worker and outbox contract. The run and step own job creation, so workflow jobs use the workflow's deduplication scope. The store checkpoints a successful job and advances. If its job fails or is cancelled, the run becomes terminal and records that outcome. Workflow-owned terminal jobs reject redrive, including a legacy writer that attempts the terminal-state transition.
- A wait persists its zero-based step position and event name. It consumes no job worker slot. A signal names the run, expected step, event name, and caller-supplied event ID. Signal payloads are limited to 1 MiB. Only the currently open wait can accept a new event. An early, late, or misaddressed event returns `InvalidState`. The producer can retry an early event once its wait opens.
- Acceptance commits the event receipt, checkpoint, and cursor advancement in one transaction. A verbatim redelivery returns the existing receipt even after the run settles. Reusing a run-scoped event ID with different step, name, or payload bytes returns an idempotency conflict. A previous event cannot advance a later wait with the same name.
- Checkpoints expose committed job outcomes and accepted event bytes. Subsequent jobs use the inputs captured in the plan. The terminal cursor equals the plan length on success and stays at the failed job on failure. Each mutation checks the run revision, and retries use the adapter's bounded conflict policy.

Recover by polling persisted state. Keep registered job versions available while existing workflows can still reach them. External effects retain the job store's at-least-once delivery semantics and require stable effect keys.

## M5-01b durable turns

The experimental `mira_execution::surreal::agent` module uses the existing `surrealdb` feature. Apply [0003_agent_turns](../../crates/mira-execution/migrations/0003_agent_turns.surql) with the migration identity before enabling this store. Existing job and workflow users can omit it. For rollback stop the turn workers and retain both tables together for recovery.

- Bind `AgentRun` to the authenticated tenant, principal and run. The trusted host authorizes access to this scope on every operation. Each key component and input ID follows the enqueue key bounds. Use stable opaque identifiers outside model control.
- Check `get` before processing a redelivery. Compare the input bytes to the retained payload before returning any prior outcome. Concurrent callers can both start a model request. Only the committed reservation can lead to a dispatch. Provider admission and billing remain separate concerns.
- `reserve` commits the run head and a single immutable input, versioned tool, arguments and history checkpoint before acknowledgement. History must include the host's versioned restore data and processed IDs. The store treats those bytes as opaque. Input, nonempty history and arguments together fit in 1 MiB. Retain only necessary data. Replaying the identical turn returns the existing reservation, including after later revisions. A changed turn for the same key conflicts.
- `latest` restores a known run. Revisions start at one and advance by one after completion or revocation. Only one action is allowed per turn. A pending or dispatched action blocks advancement.
- `dispatch` evaluates a trusted synchronous policy against the stored action and scope. Check the current grant, tool version and decoded arguments. A committed denial revokes the turn permanently. Only the winning allowed transaction returns the action. Recheck external permissions at the effect boundary because grants can change after the callback.
- A dispatched turn indicates permission to attempt the action. It does not establish delivery. After an ambiguous commit or crash, reconcile with the destination using the same store, tenant, principal, run and input identity. Never infer that a missing acknowledgement permits a repeat. If the outcome is unknown the run stays blocked. `complete` records a trusted receipt of at most 1 MiB and rejects changed receipts.

No automatic model execution, external side effects or Infinity dependencies are introduced by this store. A complete end-to-end adapter must still validate its checkpoint format and integrate cost and cancellation controls.

## M5-02 durable policy

Apply [0004_agent_policy](../../crates/mira-execution/migrations/0004_agent_policy.surql) after 0003 with the migration identity. It extends the turn phase constraint and adds three private tables. Existing pending turns retain ordinary dispatch semantics. Drain or reconcile them before changing policy. Stop policy workers for rollback. Retain and restore the head, turn, budget, call and consumption tables together. Older workers cannot process turns awaiting approval.

### Provider admission

The host authenticates and authorizes the tenant, principal and run on every operation. Use a stable host-generated call key per logical request. Preserve the request mapping, versioned provider profile and independent usage evidence for reconciliation. The usage-only API retains counts and profile identity. Opt into [response recovery](#response-recovery) for calls whose results must survive a restart. The first successful reservation fixes the run's token, integer credit and call limits across all profiles.

1. Before sending a request, call `reserve_call` with exact input tokens, the enforced output cap and a conservative maximum price in host-defined credits. All three must be positive and the token sum must fit in a `u32`. Only `Inserted` permits one send. Identical retries return `Existing` even after settlement. Changed terms conflict.
2. A pending call holds the full amount and blocks other calls. Check `remaining` after a restart or timeout. Cancellation, missing metadata and ambiguous delivery leave the hold intact. Never resend on the strength of an unknown result.
3. Call `settle_call` only after verifying the provider receipt against the request, actual output and pricing profile. The store requires equal input counts and positive output and charges within the reservation. It refunds unused tokens and credits once. Each admission permanently spends one call. Repeated identical usage returns `Existing`. Conflicting settlement fails. If the host cannot establish usage, the run stays blocked.

### Bounded host input admission

The [isolated root driver](../../experiments/infinity-local/tests/local/inputs.rs) owns one Infinity step-mode system exclusively. The runtime semaphore bounds active systems, the input gate bounds host submissions to each handle, and provider admission separately controls generation. None of these grants tool authority.

- Submit one input while idle. Only the trusted recovery driver may prefix it with one known duplicate. Validate both envelopes before arming the provider slot. The host checks the checkpoint and destination receipt separately. Callers cannot rely on a duplicate producing an event.
- Each envelope must match the root, fit in 8,192 serialized bytes and carry plain text or one text result for the fixture tool call. Reject metadata, synthetic flags, display overrides and subscriptions. Each deduplication key must contain 1–128 printable non-space ASCII bytes. The two keys in a batch must differ.
- While a round is active, another submission returns `Busy` immediately. A second finish after success returns `NoActiveRound`. Two accepted batches exhaust the handle, including redeliveries within those batches. This allows at most four host messages across the two restored rounds.

### Bounded internal and observer queues

The [recovery probe](../research/infinity-report.md#m5-02-bounded-step-execution) drives one root with one local task per admitted step. It disables built-ins and deferral. Automatic input callbacks have zero capacity. A fallback tool error, child message or other attempted loopback fails immediately and invalidates the step. The separate host tool queue accepts one validated request. Only the host may supply the verified result.

The synchronous observer discards display payloads and retains one completion marker per step. A foreign thread, duplicate completion or diagnostic event invalidates the step. Infinity 0.2.0 can signal completion after a provider error and before tool dispatch. Require both the marker and a successful, matching root outcome after dispatch. A skipped duplicate cannot reopen admission.

The host grants one provider attempt per root step. Bind it to the root and resolved model ID. Share that attempt across all model resolutions, including immediate retries after context overflow. Reject mismatches before dispatch and consume the attempt even on mismatch. Retire the grant when the step ends. A retained provider cannot spend a later grant.

Each step has a four-second cooperative timeout, including provider waits. Dropping a polled finish aborts the task and retires the handle. Explicit shutdown aborts and joins an active task. Reconcile durable state before recovery. Cancellation cannot undo committed work. The probe does not support live subscriptions, child delegation or automatic retry.

### Infinity request admission

In the [isolated mock adapter](../../experiments/infinity-local/tests/local/policy/durable_model.rs), the host issues one shared slot per round. It supplies the expected ordered conversation and the registered tool definitions before sending the next input to Infinity. Derive restored history from a validated checkpoint, verified tool receipt and known prior reply. Never use the incoming provider request as its own authorization.

Both fresh generation and replay consume the slot on the first attempt, including a mismatch. A mismatch rejects the request before accessing the store or provider. This check grants no tool execution permission. Replay additionally verifies the complete normalized request against the durable binding, including the system preamble.

### First-use system prompt validation

The host selects the prompt policy when it issues the slot. Direct accounting probes require an absent preamble. Every durable Infinity root request, including the first request before a stored binding exists, requires the [pinned fixture prompt](../research/infinity-report.md#m5-02-first-use-system-prompt). Validate it before reservation, provider dispatch or response lookup.

- Bound the preamble to 8,192 UTF-8 bytes. The existing overall context limit also applies.
- Match the exact thread suffix using the host-bound run ID for both current and root thread. Require lowercase UUID syntax. The host remains responsible for authenticating the run.
- Verify the SHA-256 digest of the remaining bytes against the independently pinned Infinity 0.2.0 default prompt. Reject any extra prompt, whitespace change, missing prompt or unknown format. Never learn the expected digest from a request.

### Trusted provider prompt

The [isolated policy](../../experiments/infinity-local/tests/local/policy/prompt.rs) accepts only host-selected profiles. For durable root calls, reject runtime overrides of the output cap and provider parameters. Validate the original request against the context limit before substituting the host instructions. Keep the ordered messages and tool definitions separate from the system prompt.

For `offline-double-v1`, replace the entire validated Infinity preamble with the fixed `DOUBLE_V1` text. Never interpolate thread IDs, user input, tool output or provider data into the template. Check the outbound request size again. Compute reservations, usage and the durable binding from the exact outbound request. Apply the same transformation on recovery. An unexpected profile or changed request bytes prevent reuse of a stored response. Direct accounting and receipt probes retain `offline-v1` and reject any preamble.

A template change needs a new profile version. Use fresh disposable databases for these tests. Older root calls bound to the upstream preamble cannot be replayed under the new policy. Do not relabel saved calls or resend an unresolved request. A prompt match conveys no authority to invoke tools, delegate work or select a provider. Production prompt selection remains an owner decision.

### Response recovery

Apply [0005_agent_responses](../../crates/mira-execution/migrations/0005_agent_responses.surql) after 0004 with the migration identity. Drain older writers or isolate them from these runs before enabling recovery. Earlier binaries can settle a bound call without saving its response. For rollback, stop new admissions and finish or reconcile bound calls with the compatible worker. Keep response rows, call bindings, budgets and checkpoints together through backup, restore and the entire redelivery window. Usage-only calls continue to work on 0004 and cannot be upgraded retroactively.

1. The trusted host authorizes the tenant, principal, run and operation, preserves the input identity and reconstructs the normalized request deterministically. Pass a stable binding covering the complete request and settings to `reserve_request`. Only `Inserted` authorizes one provider request. Use the same key and binding after any ambiguous result.
2. Validate the complete bounded stream and usage before releasing any output. `settle_response` commits the refund, final usage and opaque response in one transaction. Binding and response must each be nonempty and together fit in 1 MiB. Reserve enough space for the encoded response. An identical retry returns `Existing`. A different binding, response, usage or call profile conflicts. A failed write leaves the reservation pending unless the transaction already committed.
3. Check for an existing turn before rebuilding a missing checkpoint. With the original scope, key, terms and binding, use read-only `recover_response` and verify the format, contents and usage before replay. Keep all ordinary tool validation, approval and dispatch checks. A returned response is never permission to run a tool. Missing, corrupt or incompatible evidence requires reconciliation. Never use a new key or contact the provider to fill the gap.

Treat bindings and responses as sensitive data. The store persists supplied bytes without encryption at the application layer. Keep secrets out of them, restrict database and backup access and define retention before activation. The isolated mock uses full synthetic request bytes and versioned JSON chunks. A host can supply a stable cryptographic digest of a canonical request as its binding if it can reconstruct the request independently.

### Reconciliation before settlement

For a call admitted with `reserve_request`, a lost stream can leave the run blocked even when the provider finished. Authorize access to the original tenant, principal, run and call. Use `remaining` to identify a pending key. Keep the original store namespace and provider profile stable. No additional migration beyond 0005 is required.

Call `reconcile_response` with the scoped run, original key and a trusted read-only lookup. The store checks that the call is bound and pending before passing the scope, key and persisted profile to the callback. It skips lookup for a settled call with a retained response. The callback runs at most once per invocation, outside database transactions and conflict retries. The operation timeout includes lookup. Use nonblocking, cancellation-safe I/O, bound concurrency and receipt size at the source, and give the reader no generation or write capability.

- Return a `ProviderReceipt` only after authenticating the independent source, checking the complete response, verifying usage and pricing, and correlating the original request. The store compares scope, call key, profile, limits and exact request binding. The ordinary settlement transaction saves the response and refunds unused budget once. Concurrent identical evidence converges. Conflicting evidence arriving during settlement fails.
- `Settled` and `AlreadySettled` allow ordinary `recover_response` checks. They confer no tool permissions. A retry after a lost settlement acknowledgement can return `AlreadySettled` without invoking the reader.
- Return `None` when final evidence is absent. `Unresolved` describes this lookup only. Another worker may have settled concurrently. Missing receipts, lookup errors and invalid evidence do not release holds. After a timeout or cancellation, recheck durable state with the same identity. Never synthesize usage from partial output, use a fresh key or repeat generation to resolve uncertainty.

### Tool approval

Decide whether approval is required before reservation. Use `reserve_for_approval` for consequential actions. Both reservation modes read as `Pending`, but ordinary `dispatch` cannot release a protected turn. The trusted host supplies an authenticated human decision to `dispatch_approved`. Bind the original scope, immutable turn including versioned tool and exact arguments, run-scoped nonce and absolute expiry outside model control. Never reconstruct a decision from the current request alone.

The store checks the live permission callback independently. Denial revokes the turn. A successful transaction consumes the nonce and marks dispatch together, checking server time strictly before expiry at the guarded update. Only the winner receives the action. Recheck permissions and any execution deadline at the destination. Reconcile a lost acknowledgement as for ordinary dispatch. The store provides no human authentication, model transport, child budget allocation or automatic recovery of missing usage.

## M5-02 typed tools and cancellation

The experimental [runtime module](../../crates/mira-execution/src/state/surreal/agent/runtime.rs) uses the same SurrealDB feature and migrations as durable policy. Register each approved tool explicitly by constructing a shared `ToolAdapter` around a host implementation of `ApprovedTool`. The adapter captures one versioned key. Only the trusted host selects the implementation, authenticates the decision and authorizes execution and cancellation for the scoped input. Keep the provider and its built-in tools outside this boundary. The isolated Infinity consumer uses a mock and disables built-ins.

- Reserve the turn with `reserve_for_approval`. Pass the authenticated scope, input key, approval and a Tokio one-shot receiver to `invoke`. Keep the sender alive until completion or send cancellation and await the invocation. While waiting for a decision, an authorized host can call `cancel_pending` directly without creating an approval.
- Share one instance per registration. It accepts 1–1024 concurrent invocations without queuing. A busy adapter returns `WorkerBusy` before any write, including cancellation. Bound host admission separately for direct store operations. Validate arguments strictly in `decode`. The adapter requires an exact version match, and checks the live grant during dispatch and again before execution. Policy callbacks must tolerate retries.
- A cancellation already visible at admission revokes the matching pending turn. A dropped sender has the same effect. The dispatch transaction runs to completion even if cancellation arrives during the write. If dispatch wins, cancellation can leave a consumed approval and a dispatched turn even before the handler starts.
- The handler timeout is positive and at most seven days. Store calls have separate timeouts. Cancellation or timeout drops the cooperative handler future. Keep work inside it and enforce authorization, deadlines and stable idempotency keys at the destination. Detached work, blocking code and committed remote effects cannot be stopped by dropping the future.
- Validate the typed output against the input in `receipt`. After the handler returns, recording a valid receipt takes priority over late cancellation. Only successful completion returns the typed output. On `Interrupted`, `TimedOut`, handler or receipt failure, or an ambiguous store error, read the turn and reconcile any dispatch against the destination. Never automatically retry a dispatched turn.

## Agent runtime

Infinity handles its supported runtime responsibilities through a dedicated optional adapter. Mira owns public run contracts, tool registration and security policies. Define agent identity, parent run, principal delegation, model/provider profile, input/output schema, permissions, deadlines, budget and event stream. Use fake providers by default in tests. Persist enough metadata for debugging without storing unbounded sensitive prompt history.

- Explicit typed tools with input validation, scoped credentials and permission checks on every invocation. Never give a model unrestricted ORM, shell, filesystem or network access by default.
- Treat model output and external documents as untrusted. Tool output cannot expand permissions or override system policy. Enforce egress and sandboxing at actual execution boundaries.
- Budget per run, agent, provider and optionally user/project; track input/output tokens, monetary limits where supported, iterations, tool calls and elapsed time. Reserve budget before dispatch and reconcile reported usage; stop safely when estimates or provider metadata are missing. Parent/child budgets cannot be multiplied silently.
- Human approval for configured consequential actions: bind decision to exact action, arguments, principal, expiry and nonce; reject changes after approval and replayed decisions. Default-deny when policy cannot be resolved.
- Lifecycle: start, observe, pause when supported, signal, cancel, retry/redrive with authorization. Approval is not authorization to perform unrelated actions.
- No AI provider dependency or network traffic in ordinary web applications. Explicit feature and config activation required.

## Minimum verification

Restart after state persistence; crash before/after an external side effect; duplicate or out-of-order events; concurrent claims; expired leases; retry exhaustion; approval replay; prompt injection attempts; unauthorized tool calls; token exhaustion; cancellation during a tool call; child delegation; provider unavailable; no-AI dependency graph. Document expected behavior and observed results. Infinity-specific behavior must be verified in its pinned version.
