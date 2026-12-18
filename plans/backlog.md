# Initial backlog

Items are open unless marked otherwise. Acceptance details in the linked specifications. Agents must not claim completion without evidence.

M0 research evidence is recorded in the [baseline report](../docs/research/baseline-report.md) (M0-01–05 and M0-07), [dependency inventory](../docs/research/dependency-inventory.md) (M0-06), and [Infinity report](../docs/research/infinity-report.md) (M0-08). M0-06 has open deployment-graph and security review gates. Distribution licensing review is deferred for private self-hosting. The [owner decision](../docs/adr/0004-baseline-selection.md) closes M0-09.

| ID | Milestone | Work item | Done when |
|---|---|---|---|
| M0-01 | M0 | Confirm candidate origin and license — done | Pinned sources, dates and license evidence recorded |
| M0-02 | M0 | Audit Loco — done | Report covers rubric and blockers |
| M0-03 | M0 | Audit Cot — done | Same rubric and evidence |
| M0-04 | M0 | Audit official Laravel Rust — done | Same rubric; verify beta limitations |
| M0-05 | M0 | Audit Reinhardt and clean comparator — done | Same rubric; verify canonical repository |
| M0-06 | M0 | Dependency and security inventory — inventory delivered | Resolved graph or documented resolution blocker |
| M0-07 | M0 | Admin extension feasibility — done | Concrete extension points and effort estimate |
| M0-08 | M0 | Infinity documentation/source review — done | Report distinguishes guarantees, observations and gaps |
| M0-09 | M0 | Baseline decision — done | Owner approved ADR 0004 for private self-hosting |
| M1-01 | M1 | Establish the clean Axum core — done | Pinned Rust and dependency provenance, locked build, reference app smoke and route tests. [Verification](status.md#m1-http-baseline) |
| M1-02 | M1 | Establish checks and supply-chain records — in progress | [Independent checks](status.md#m1-supply-chain-checks) implemented. Private checks pass locally. [Staged vet reviews](../docs/research/supply-chain-review.md#staged-review) remain for 89 priority and 266 other versions. Hosted verification pending. |
| M2-01 | M2 | Generic reference app and DB — done | Tested versioned migrations, readiness, and item CRUD. [Evidence](status.md#m2-reference-migrations-and-crud) |
| M2-02 | M2 | Auth/policy and secure defaults — in progress | Session revocation during item uploads is denied at the mutation boundary; revoked, replaced, and expired session denial and unchanged database state passed in the disposable reference-app CRUD suite. Wider authorization policy remains open. [Evidence](status.md#m2-reference-sessions-and-authorization) |
| M2-03 | M2 | CLI/scaffold verification — done | Generated app resolves offline, serves liveness, rejects unsupported commands and runs the [route tutorial](../docs/guides/first-route.md). [Fresh lockfile check](status.md#standalone-app-and-tutorial-verification) [Verification](status.md#m2-minimal-app-scaffold) |
| M2-04 | M2 | [Built-in HTTPS](../docs/specs/web-foundations.md#https) — in progress | Supplied certificates, the local ACME lifecycle, and reverse-proxy forwarding and redirects are verified. Public Let's Encrypt staging and production enablement remain open. [Proxy verification](status.md#m2-reverse-proxy-https) · [ACME verification](status.md#m2-acme-http-01) |
| M2-05 | M2 | [Authenticator-app two-factor authentication](../docs/specs/web-foundations.md#user-authentication) — verified locally | QR enrollment, second-factor sign-in, recovery, reset, and admin protection in the reference app and CLI scaffold. [Pebble admin verification and CI](status.md#m2-acme-authentication) |
| M2-06 | M2 | [Graceful shutdown across server modes](../docs/specs/web-foundations.md#https) — verified locally | Signal-driven request draining and deadline enforcement verified for loopback, supplied-certificate HTTPS, reverse proxy, and ACME. [Verification](status.md#m2-graceful-shutdown) |
| M3-01 | M3 | Admin metadata registration — implemented | Explicit model descriptors validated. `Cargo.lock` includes the local `mira-admin` package. [Evidence](status.md#m3-01-admin-metadata-registration) |
| M3-02 | M3 | Admin list/forms/mutations — implemented | The TOTP reference and generated apps serve owner-scoped item CRUD with session-bound CSRF, accessible server-rendered forms, and atomic SurrealDB audit. [Evidence](status.md#m3-02c-mounted-admin-and-surrealdb-audit) |
| M4-01 | M4 | Durable job contract — done | M4-01a delivers the contract and worker. M4-01b verifies fenced recovery, outbox deduplication, and transactional redrive against a restarted SurrealDB server. [Contract](status.md#m4-01a-job-contract-and-worker) · [Database verification](status.md#m4-01b-surrealdb-job-store-and-restart) |
| M4-02 | M4 | Minimal workflow — done | Versioned job steps and named event waits recover from persisted cursors and receipts across SurrealDB restarts. [Evidence](status.md#m4-02-durable-workflows) |
| M4-03 | M4 | Worker settlement and restart coverage — hosted verification pending | Stalled writes release worker slots at the earlier deadline. Both private-fixture restart tests must run and pass in CI. [Evidence](status.md#m4-03-worker-settlement-and-restart-coverage) |
| M5-01 | M5 | [Infinity local spike](../docs/research/infinity-evaluation.md) — verified locally | [Local evidence and adoption limits](../docs/research/infinity-report.md#decision-and-remaining-limits). Production integration requires owner approval. |
| M5-01a | M5 | Isolated runtime and restart — verified locally | [Mock model, typed tool, shutdown, denials and split-state replay](status.md#m5-01a-isolated-infinity-runtime) |
| M5-01b | M5 | Durable input and action recovery — verified locally | [Scoped reservations, rollback, restart, competing dispatch and revoked grants](status.md#m5-01b-durable-turns) |
| M5-01c | M5 | Connect the isolated runtime to durable turns — verified locally | [Real checkpoint validation, admission, pending cancellation and receipt recovery](status.md#m5-01c-durable-infinity-checkpoint) |
| M5-01d | M5 | Provider budget and approval checks — verified locally | [Mock provider reservations, usage settlement, denial and approval replay](status.md#m5-01d-provider-budgets-and-approvals). |
| M5-02 | M5 | Mira adapter and policy — in progress | [Durable policy](status.md#m5-02-durable-policy) and [typed tools and cancellation](status.md#m5-02-typed-tools-and-cancellation) verified locally. [Restored provider accounting](status.md#m5-02-restored-provider-accounting) verified locally. [Settled response recovery](status.md#m5-02-settled-response-recovery) verified with a reconstructed checkpoint. [Pre-settlement reconciliation](status.md#m5-02-provider-reconciliation) verified locally with independent final receipts. Calls without conclusive evidence remain blocked. [Request admission](status.md#m5-02-request-admission) checks ordered history and tools. [First-use prompt validation](status.md#m5-02-first-use-system-prompt) covers the pinned root-thread mock. [Host input admission](status.md#m5-02-bounded-host-inputs) bounds the fixture handle. Internal and observer queues and production prompt policy remain open. Keep Infinity isolated pending dependency review. |
| M5-03 | M5 | Agent admin view and optional profiles | [Seven non-AI graphs](status.md#m5-03-dependency-isolation) verified locally. Authorized status and controls remain open. |
| EX-01 | Examples | [Task REST API](../examples/rest-api/) — verified locally | [CRUD, filtering, validation and concurrent updates](status.md#runnable-examples) |
| EX-02 | Examples | [Session auth service](../examples/auth-service/) — verified locally | [Registration, password sign-in, profile and revocation](status.md#runnable-examples) |
| EX-03 | Examples | [Folio bookstore](../examples/bookstore/) — verified locally | [Customer checkout, simulated payments and staff administration](status.md#runnable-examples) |
| EX-04 | Examples | [Authentication cookbook, phase 1](../examples/auth/) — verified locally | [Five runnable recipes, walkthroughs and live tests](status.md#authentication-cookbook) |
| EX-05 | Examples | [Local example settings](../examples/README.md#local-environment-files) — verified locally | [Private templates and step-specific credentials](status.md#local-example-settings) |
| EX-06 | Examples | [Disposable Docker Compose demos](../examples/docker/) — verified locally | [Eight startup checks and cookbook clients](status.md#docker-compose-examples) |
| M6-01 | M6 | Quality and productivity measurements | Reproducible benchmark report |
| M6-02 | M6 | Preview release review | Docs, risks, migration and security checks |

Do not add backlog work from unrelated applications. New framework features must describe a generic use case, priority, security implications, and testable acceptance criteria.
