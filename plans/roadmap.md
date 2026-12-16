# Development roadmap

No calendar estimates are assumed. Each milestone is a decision or working slice with an exit gate. Scope is intentionally smaller than the long-term feature catalog.

| Milestone | Scope | Exit gate | Status |
|---|---|---|---|
| M0 — Research | Source audit, baseline comparison, dependency inventory, Infinity evaluation plan | Owner approves baseline and initial architecture for private use based on recorded provenance, applicable terms and security evidence | Complete for private use |
| M1 — Clean core | Original Axum core, stable toolchain, build/test setup | Original tests and documented checks run; provenance retained; first reference app builds | Core delivered, supply-chain checks open |
| M2 — Web foundations | Config, HTTP and built-in HTTPS, first-release database, auth/policy with QR-based TOTP, migrations, CLI | Scaffolded CRUD app runs over HTTPS with verified two-factor login, negative tests and graceful shutdown | Implemented locally, wider policy and public ACME open |
| M3 — Admin | Model registration, forms, CRUD, search/filter, audit | New model registered without bespoke UI; permissions and adversarial tests pass | Implemented |
| M4 — Durable execution | Jobs, persisted state, retries, lease recovery, minimal workflows | Fault-injection demo recovers, no unsupported exactly-once promises | Implemented, hosted restart check pending |
| M5 — AI profile | Infinity spike completion, adapter, typed tools, approvals and budgets | Local fake-provider run survives restart; negative permissions tests; no-AI build isolated | Typed tools and cancellation verified locally, production adapter open |
| M6 — Preview release | Integrated reference app, docs, CI, supply-chain controls, benchmarks | Reproducible inputs, measured quality, known limitations, owner approves preview | Planned |
| M7 — Hardening | P1 features driven by gaps, streaming, scheduling, OpenAPI, auth extensions | Tested production profiles and operational recovery; stable API decision separately | Planned |

[Current evidence](status.md) and [open work](backlog.md) track each gate. M5-02 verified typed tools, cancellation, shared provider budgets, settled response recovery and receipt reconciliation in the isolated Infinity consumer. Keep production integration gated on dependency review and runtime conformance. Complete the M1 supply-chain checks before adding production dependencies and resolve M2 policy and HTTPS gaps before preview. Optional AI remains part of the intended preview, subject to recovery and permission tests.

The initial delivery target is private self-hosting. A choice of Mira's distribution license and review of external distribution or hosted database-service terms are deferred until the owner proposes one of those uses. Preserve upstream licenses and notices during development.
