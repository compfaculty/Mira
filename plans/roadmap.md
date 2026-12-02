# Development roadmap

No calendar estimates are assumed. Each milestone is a decision or working slice with an exit gate. Scope is intentionally smaller than the long-term feature catalog.

| Milestone | Scope | Exit gate |
|---|---|---|
| M0 — Research | Source audit, baseline comparison, dependency inventory, Infinity evaluation plan | Owner approves baseline and initial architecture for private use based on recorded provenance, applicable terms and security evidence |
| M1 — Controlled import | Import approved source or minimal clean core, stable toolchain, build/test setup | Original tests and documented checks run; provenance retained; first reference app builds |
| M2 — Web foundations | Config, HTTP and built-in HTTPS, first-release database, auth/policy with QR-based TOTP, migrations, CLI | Scaffolded CRUD app runs over HTTPS with verified two-factor login, negative tests and graceful shutdown |
| M3 — Admin | Model registration, forms, CRUD, search/filter, audit | New model registered without bespoke UI; permissions and adversarial tests pass |
| M4 — Durable execution | Jobs, persisted state, retries, lease recovery, minimal workflows | Fault-injection demo recovers, no unsupported exactly-once promises |
| M5 — AI profile | Infinity spike completion, adapter, typed tools, approvals and budgets | Local fake-provider run survives restart; negative permissions tests; no-AI build isolated |
| M6 — Preview release | Integrated reference app, docs, CI, supply-chain controls, benchmarks | Reproducible inputs, measured quality, known limitations, owner approves preview |
| M7 — Hardening | P1 features driven by gaps, streaming, scheduling, OpenAPI, auth extensions | Tested production profiles and operational recovery; stable API decision separately |

M0 is the only authorized starting work. After M1, reuse working baseline features instead of rewriting them. M3 and M4 can run in parallel once shared auth/data contracts are stable; M5 depends on the execution boundary. Security and tests are continuous, not deferred to M6. Optional AI support is part of the intended initial integrated preview, but must not delay a useful web/admin slice if Infinity has unresolved blockers.

The initial delivery target is private self-hosting. A choice of Mira's distribution license and review of external distribution or hosted database-service terms are deferred until the owner proposes one of those uses. Preserve upstream licenses and notices during development.
