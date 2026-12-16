# Explore retries and recovery

Imagine an HTTP request that starts a report export. The client can retry a request after a lost response. A worker can also stop halfway through an export. Those are two different reasons for work to happen twice.

Mira's job API lives in the separate `mira-execution` crate. The sample HTTP server starts no worker. Run the following experiments from the Mira checkout. Each command should report **one passed test**. The [contract tests](../../crates/mira-execution/tests/contract.rs) use an in-memory test store and controlled time. They exercise worker decisions without a live database.

## 1. The client submits twice

```sh
cargo test --locked -p mira-execution --test contract idempotency_is_stable_through_retries_and_terminal_state -- --exact
```

The first enqueue inserts a job. Reuse the same job version, enqueue key and payload bytes and the store returns the existing ID. Change the bytes while reusing the key and you get `IdempotencyConflict`.

For the export, assign a stable request ID when the user clicks **Export**. Keep that ID and the original serialized input across network retries. Give a later intentional export a new ID. Include the appropriate account scope in your key design.

## 2. The worker stops

```sh
cargo test --locked -p mira-execution --test contract dropping_worker_recovers_the_job_for_another_worker -- --exact
```

The test cancels the worker task after the handler starts. The record stays `Running` until the lease expires. The replacement worker first schedules a retry. After the backoff, the next attempt succeeds. **The handler ran twice.**

If finishing the report should trigger one notification, use a stable effect key for that notification across attempts. Stage the effect through the outbox and have the destination deduplicate deliveries. An attempt number changes during recovery and would defeat that check.

## 3. The store loses the reply

```sh
cargo test --locked -p mira-execution --test contract timeout_and_ambiguous_completion_preserve_store_truth -- --exact
```

Two calls return `StoreUnavailable`. One job is still running. The other already succeeded because the store committed before the reply was lost. Look up the original job before deciding whether to retry. Creating a replacement with a new ID could send the report twice.

## Build on these experiments

| Decision | Where to look |
| --- | --- |
| Choose a job version, payload limit, retry budget and lease | [Job definitions and registration](../../crates/mira-execution/src/definition.rs) |
| Limit concurrent handlers and bound storage waits | [Worker implementation](../../crates/mira-execution/src/worker.rs) |
| Persist jobs across process restarts | [SurrealDB adapter](../specs/execution.md#surrealdb-adapter) and [restart suite](../../crates/mira-execution/tests/surreal_restart.rs) |
| Pause until an external event arrives | [Durable workflows](../specs/execution.md#m4-02-durable-workflows) |

The in-memory store belongs to the test suite. Use the restart suite with the approved database fixture to check durability. Infinity integration remains experimental and separate from these jobs.
