# Current status

Last updated: 2026-12-02.

- Project name and broad product direction: agreed.
- Baseline: clean Axum proposed in [ADR 0004](../docs/adr/0004-baseline-selection.md). Owner approval pending.
- Database: SurrealDB-first evaluated for application data and framework state. Synthetic SurrealDB and PostgreSQL fixtures passed, including stale-worker denial and restore. Remote SDK smoke passed.
- Infinity: preferred external dependency, subject to evaluation; no integration performed.
- Toolchain, public package names, admin frontend and Mira API: pending adoption and implementation.
- Milestone M0: research delivered; baseline gate pending. See the [baseline report](../docs/research/baseline-report.md), [dependency inventory](../docs/research/dependency-inventory.md), [Infinity report](../docs/research/infinity-report.md), and [risk register](../docs/research/risk-register.md).
- Verification: isolated consumer checks, targeted upstream tests, dependency scans and synthetic database fixtures ran. See the inventory for nonzero exits and unavailable checks. A Mira workspace and benchmarks are pending.
- Adoption blockers: owner approval of BSL 1.1 distribution and downstream-use terms, three open server advisory findings, and SDK dependency review. See the [SurrealDB adoption review](../docs/research/surrealdb-adoption-review.md).
- Next action: owner reviews ADR 0004 and resolves the adoption blockers. Framework implementation and source import await that decision.

## Work log

| Date | Task | Evidence | Result / next step |
|---|---|---|---|
| 2026-12-02 | Initial planning pack | README, AGENTS, specs and roadmap | Ready for baseline audit |
| 2026-12-02 | SurrealDB-first M0 research | Pinned source comparison, isolated check results and proposed ADR 0004 | Clean Axum + SurrealDB recommended conditionally; PostgreSQL remains the fallback for owner review |
| 2026-12-02 | SurrealDB artifact triage | 17 dispositions, capability checks, BSL distribution review | Tested SurrealDB pin remains blocked; baseline awaiting owner approval |
