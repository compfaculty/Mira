# Proposed architecture

The diagram shows the intended boundaries. The [current workspace](#current-workspace) keeps the experimental AI runtime separate from the framework.

```mermaid
flowchart TD
    APP[Independent application] --> API[Mira public facade]
    API --> WEB[Web and middleware]
    API --> DATA[Models and persistence]
    API --> ADMIN[Model-driven admin]
    API --> EXEC[Execution contracts]
    ADMIN --> DATA
    ADMIN --> POLICY[Identity and authorization]
    ADMIN --> EXEC
    WEB --> POLICY
    EXEC --> JOB[Durable jobs and workflows]
    EXEC --> AGENT[Optional Infinity adapter]
    AGENT --> INF[External Infinity runtime]
    JOB --> DATA
    WEB --> AX[Audited HTTP stack]
```

## Logical modules

| Boundary | Owns | Must not own |
|---|---|---|
| Core/facade | Configuration, lifecycle, public errors, extension registration | Application models or provider internals |
| Web | Routing, request context, responses and middleware integration | Database schema and agent storage |
| Data | Model metadata, migrations, transactions and repositories | UI, auth policy decisions |
| Auth/policy | Principal, authentication, authorization, audit context | Model provider credentials |
| Admin | Generic model and execution management views | Bypassing validation or authorization |
| Execution | Run identifiers, state, job/workflow contracts, cancellation, budgets | Concrete provider API types |
| Infinity adapter | Translation, runtime lifecycle and compatibility | Public application-facing business logic |
| CLI/templates | Repeatable project generation and commands | Production credentials or hidden network operations |

The approved baseline uses Axum, Tower and Tokio, with the remote Rust SDK for one self-hosted SurrealDB Community server. Use versioned SurrealQL migrations and a typed model boundary, and keep authorization in Mira's service layer. Share the database across web and worker processes for application data, sessions, audit, jobs and workflow state. Adding another supported database requires a separate decision. [ADR 0004](adr/0004-baseline-selection.md)

## Current workspace

- `crates/mira` provides the public HTTP API. `mira-admin` handles model registration and admin pages. `mira-execution` provides jobs, workflows and durable policy storage.
- `crates/mira-cli` generates standalone apps from its embedded templates and shared reference sources.
- [Examples](../examples/) exercise the framework. Integration tests live alongside their respective packages.
- [Infinity experiments](../experiments/infinity-local/) have a separate manifest and lockfile. The production adapter remains open.

## Design principles

- Dependency direction flows from application to framework to infrastructure. No reverse dependencies on specific apps.
- Default to a modular monolith and a separate worker process from the same application build if needed. No mandatory microservices, Kubernetes or distributed coordination for simple apps.
- Keep integration APIs typed and object-safe or generic as appropriate. Do not choose a trait-object architecture until real use cases establish the need.
- Use a durable store as source of truth for job and workflow state; event notifications are hints unless backed by transactional delivery. See execution spec.
- Use an explicit model-admin metadata layer instead of runtime reflection assumptions. Keep metadata declaration close to registered model types.
- State ownership and versioning are part of the public contract. In particular, an Infinity adapter does not eliminate runtime state migration costs.
