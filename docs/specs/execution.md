# Execution, workflows and AI agents

## Execution classes

HTTP handlers are short-lived request operations. Jobs are deterministic background tasks. Workflows coordinate persisted steps, waits and external events. Agents make bounded, nondeterministic model-driven decisions and use explicitly registered tools. Ordinary CRUD, calculations, access checks and transactions remain deterministic code.

## State model

```mermaid
stateDiagram-v2
    [*] --> Queued
    Queued --> Running
    Running --> WaitingEvent
    Running --> WaitingApproval
    Running --> RetryScheduled
    WaitingEvent --> Queued
    WaitingApproval --> Queued
    RetryScheduled --> Queued
    Running --> Succeeded
    Running --> Failed
    Running --> CancelRequested
    CancelRequested --> Cancelled
    Queued --> Cancelled
    WaitingEvent --> Cancelled
    WaitingApproval --> Cancelled
```

Illustrative states. The final contract must define legal transitions, terminal-state immutability, optimistic concurrency or transactional locking, lease recovery, stale-worker fencing and cancellation behavior. Cancellation may not undo a completed external effect.

## Durable jobs and workflows

Store a versioned definition, typed input/result schema, run ID, current state, attempt count, lease/heartbeat, deadlines, event cursor and audit correlation. Use an atomic claim strategy and bounded concurrency. Define at-least-once delivery, retry backoff/jitter, maximum attempts, timeout, dead-letter inspection and redrive authorization. Use idempotency keys and transactional outbox/inbox when coordinating database state with external events. Do not promise exactly-once effects on arbitrary external systems. Use compensation or reconciliation for non-transactional effects.

Workflow waits release active worker resources. Persist waiting state before acknowledgement. A deterministic workflow cannot simply replay arbitrary nondeterministic code; persist outcomes or use explicit versioned state transitions. Specify migration semantics before changing a workflow definition used by live runs. The first release may support a small persisted sequence rather than a general DAG engine.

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
