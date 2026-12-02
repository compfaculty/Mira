# Requirements and scope

Priority: P0 = first useful release; P1 = next stable increments; P2 = optional later. These are target capabilities, not claims about existing code. Reuse audited baseline functionality rather than reimplementing it.

| ID | Priority | Capability | Acceptance summary |
|---|---|---|---|
| WEB-01 | P0 | Routing, typed extraction, JSON, middleware, structured errors | Validated request/response contracts; consistent 4xx/5xx; bounded request body |
| WEB-02 | P0 | Health, readiness, config, graceful shutdown | Startup validates configuration; no new work after drain; secrets redacted |
| WEB-04 | P0 | [Built-in HTTPS and optional automatic certificates](specs/web-foundations.md#https) | Supplied certificates and opt-in Let's Encrypt work in a self-hosted app; renewal, invalid configuration and proxy trust are verified |
| DB-01 | P0 | Default database, typed models and migrations | Typed entities, transaction rollback, migration from empty DB and previous schema; proposed SurrealDB profile subject to ADR 0004 |
| AUTH-01 | P0 | User identity, session auth, password hashing, logout | Secure cookies, session rotation, expiry/revocation, negative auth tests |
| AUTH-02 | P0 | Authorization and CSRF | Deny by default; model/action/record policy; server-side CSRF enforcement |
| AUTH-04 | P0 | [Authenticator-app two-factor authentication](specs/web-foundations.md#user-authentication) | QR enrollment, TOTP login and single-use recovery codes ship in the scaffold; replay and partial auth bypass are denied |
| ADMIN-01 | P0 | Registered model admin | CRUD, list, search, filters, sorting, pagination and validation without per-model UI code |
| ADMIN-02 | P0 | Admin audit and least privilege | Unauthorized reads/writes blocked; secrets omitted; mutation audit recorded |
| JOB-01 | P0 | Durable background queue | Retry, lease recovery, dead-letter state, idempotency, concurrency limits |
| CLI-01 | P0 | Scaffolding and migration commands | Generate and run a reference app; generated code compiles and is documented |
| OBS-01 | P0 | Structured logs, request/job IDs | Correlation and secret redaction; health endpoints |
| AI-01 | P0 optional | Infinity-backed agent execution | Fake provider + approved typed tool; durable pause and restart; no AI dependency in core build |
| AI-02 | P0 optional | Agent control plane | Status, cancel, budget, approval, audit; unauthorized tool invocation rejected |
| WF-01 | P0 minimal | Persisted deterministic steps and agent wait | Restart resumes without repeating committed effects; explicit idempotency contract |
| API-01 | P1 | OpenAPI generation | Generated spec agrees with typed routes and validation |
| WEB-03 | P1 | SSE, WebSockets, uploads, streaming | Disconnect cleanup, limits, backpressure and auth tests |
| AUTH-03 | P1 | OAuth/OIDC, API keys, additional authentication factors, email flows | Standards-based reviewed implementation; no home-grown crypto |
| JOB-02 | P1 | Scheduler and advanced workflow operations | Timezone, DST, misfire policy, distributed scheduling tests |
| STORE-01 | P1 | Cache, storage and mail abstractions | Memory/Redis as appropriate; local/S3; test fakes; no forced external infrastructure |
| OBS-02 | P1 | Metrics and OpenTelemetry | Optional exporter; no telemetry by default |
| ADMIN-03 | P1 | Relations, bulk actions, export, richer permissions | Bounded bulk mutations, policy enforcement, audit |
| AI-03 | P1 | Child agents, model adapters, MCP tools | Delegated permissions and budgets, tool isolation, cancellation |
| WF-02 | P1 | Advanced orchestration | Versioned definitions, event delivery, retries, timeouts, compensation hooks |
| DX-02 | P1 | Templates, forms, generated SDKs, docs | Stable conventions and reproducible generated examples |
| EXT-01 | P2 | Additional databases, storage/runtime adapters | Only driven by demonstrated need; conformance tests |

## Cross-cutting requirements

- Self-hostable with a local development path. Evaluate SurrealDB as the single default database for application data and framework state. PostgreSQL is the research comparator and fallback for an explicit owner decision. Redis must not be a hard requirement for every app.
- Safe defaults, minimal dependencies, no hidden network calls, no default credentials, no automatic execution of model-generated code.
- Feature profiles: `core`, `web`, `admin`, `jobs`, `agents` (names provisional); test that non-AI builds do not pull in Infinity or LLM providers.
- Public interfaces documented, errors actionable, extensions possible without forking every app. Migration policy required before declaring 1.0 stability.
- Owner-defined priorities override this proposed sequencing via ADR. Avoid implementing the whole table before a working vertical slice.
