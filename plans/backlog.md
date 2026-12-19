# Development backlog

Use the [roadmap](roadmap.md) for milestone gates and [current status](status.md) for verification evidence. New framework work needs a generic use case, priority, security impact and testable acceptance criteria.

## Open work

| ID | Work | Acceptance criteria |
|---|---|---|
| M0-06 | [Dependency inventory](../docs/research/dependency-inventory.md) | Review the deployment graph and security exposure. Revisit licensing before external distribution. |
| M1-02 | [Supply-chain checks](status.md#m1-supply-chain-checks) | Complete [staged deployment reviews](../docs/research/supply-chain-review.md#staged-review), resolve [remaining warnings](../docs/research/supply-chain-review.md#advisory-triage) and confirm hosted checks. |
| M2-02 | [Authorization policy](status.md#m2-reference-sessions-and-authorization) | Verify wider object and action permissions, including denied writes with unchanged state. |
| M2-04 | [HTTPS](../docs/specs/web-foundations.md#https) | Verify public DNS, ingress and Let's Encrypt staging before production enablement. Confirm hosted fixture access and shutdown checks. |
| M4-03 | [Worker settlement](status.md#m4-03-worker-settlement-and-restart-coverage) | Repeat live verification and require both private-fixture restart tests to run and pass in CI. |
| M5-02 | [Runtime adapter and policy](../docs/research/infinity-report.md#evidence-and-next-gate) | Preserve [single-root queue limits](../docs/research/infinity-report.md#m5-02-bounded-step-execution) and [per-step admission](../docs/research/infinity-report.md#host-bound-model-admission), obtain owner approval for a production successor to the [mock prompt policy](../docs/specs/execution.md#trusted-provider-prompt) and verify recovery, permissions and accounting in the intended worker. Keep Infinity isolated until dependency review and owner approval. |
| M5-03 | [Optional profiles and agent admin](status.md#m5-03-dependency-isolation) | Confirm the hosted isolation job installs pinned uv and passes all seven non-AI graphs. Enforce authorized status access and controls. |
| M6-01 | Quality and productivity | Deliver a reproducible benchmark report. |
| M6-02 | Preview review | Verify documentation, risks, migrations, security and [deployment gates](../docs/adr/0004-baseline-selection.md#adoption-gates). Obtain owner approval. |

## Delivered work

| Items | Evidence |
|---|---|
| M0-01–05, 07–09 | [Baseline comparison](../docs/research/baseline-report.md), [Infinity source review](../docs/research/infinity-report.md) and [private baseline approval](../docs/adr/0004-baseline-selection.md) |
| M1-01 | [Axum core and reference app](status.md#m1-http-baseline) |
| M2-01, 03, 05, 06 | [Migrations and CRUD](status.md#m2-reference-migrations-and-crud), [scaffold](status.md#m2-minimal-app-scaffold), [two-factor authentication](status.md#m2-acme-authentication) and [shutdown](status.md#m2-graceful-shutdown) |
| M3-01–02 | [Model registration](status.md#m3-01-admin-metadata-registration) and [admin CRUD with audit](status.md#m3-02c-mounted-admin-and-surrealdb-audit) |
| M4-01–02 | [Durable jobs](status.md#m4-01b-surrealdb-job-store-and-restart) and [workflows](status.md#m4-02-durable-workflows) |
| M5-01a–d | [Local runtime](status.md#m5-01a-isolated-infinity-runtime), [turns](status.md#m5-01b-durable-turns), [checkpoints](status.md#m5-01c-durable-infinity-checkpoint) and [mock policy](status.md#m5-01d-provider-budgets-and-approvals) |
| EX-01–06 | [Applications](status.md#runnable-examples), [auth cookbook](status.md#authentication-cookbook), [local settings](status.md#local-example-settings) and [Compose demos](status.md#docker-compose-examples) |
