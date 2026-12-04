# Current status

Last updated: 2026-12-02.

- Project name and broad product direction: agreed.
- Baseline: clean Axum proposed in [ADR 0004](../docs/adr/0004-baseline-selection.md). Owner approval pending.
- Database: SurrealDB-first evaluated for application data and framework state. Synthetic SurrealDB and PostgreSQL fixtures passed, including stale-worker denial and restore. Remote SDK smoke passed.
- Infinity: preferred external dependency, subject to evaluation; no integration performed.
- Toolchain, public package names, admin frontend and Mira API: pending adoption and implementation.
- Milestone M0: research delivered; baseline gate pending. See the [baseline report](../docs/research/baseline-report.md), [dependency inventory](../docs/research/dependency-inventory.md), [Infinity report](../docs/research/infinity-report.md), and [risk register](../docs/research/risk-register.md).
- Verification: isolated consumer checks, targeted upstream tests, dependency scans and synthetic database fixtures ran. See the inventory for nonzero exits and unavailable checks. A Mira workspace and benchmarks are pending.
- Initial target: private self-hosting. Mira's own license and external distribution review are deferred. Applicable upstream terms and notices still apply. See [governance](../docs/07-governance.md).
- Adoption gate: owner approval of the baseline and verified ARM64 release candidate, including its residual dependency dispositions and delivery plan. The official image remains outside the candidate. See [ADR 0004](../docs/adr/0004-baseline-selection.md).
- M2 scope: built-in HTTPS with supplied certificates or opt-in Let's Encrypt, and built-in user auth with QR-based authenticator-app TOTP. Both are planned in [web foundations](../docs/specs/web-foundations.md) and tracked as M2-04 and M2-05.
- Next action: owner reviews ADR 0004. Framework implementation and source import await the baseline decision and adoption gates.

## Work log

| Date | Task | Evidence | Result / next step |
|---|---|---|---|
| 2026-12-02 | Initial planning pack | README, AGENTS, specs and roadmap | Ready for baseline audit |
| 2026-12-02 | SurrealDB-first M0 research | Pinned source comparison, isolated check results and proposed ADR 0004 | Clean Axum + SurrealDB recommended conditionally; PostgreSQL remains the fallback for owner review |
| 2026-12-02 | SurrealDB artifact triage | 17 dispositions, capability checks, BSL distribution review | Tested SurrealDB pin remains blocked; baseline awaiting owner approval |
| 2026-12-02 | Patched SurrealDB candidate | [Build, advisory and runtime verification](../docs/research/surrealdb-patched-build.md) | Three open matches resolved in the local development rebuild. Release qualification and baseline approval pending |
| 2026-12-02 | Optimized SurrealDB release candidate | [Release verification and residual triage](../docs/research/surrealdb-patched-build.md#optimized-release-verification) | Bounded ARM64 release build, server and SDK checks, and independent restore passed. Baseline approval pending |
| 2026-12-02 | Private-use scope and M2 web foundations | Roadmap, backlog, web foundations spec and governance | Distribution review deferred; HTTPS and TOTP planned for M2 |
