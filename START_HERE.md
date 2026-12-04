# Start here: first Codex session

The M0 baseline decision is complete. See [current status](plans/status.md) and the [reference app instructions](README.md#run-the-reference-app). The original M0 prompt follows.

Paste the following prompt into Codex with the Mira repository open:

> Read AGENTS.md and all linked architecture, security, baseline audit, and roadmap documents. Mira is a standalone Rust web framework, not an application. Begin only milestone M0 (baseline research). Inspect actual upstream source code for Loco, Cot, Laravel Rust, and Reinhardt at pinned revisions. Treat Infinity as a preferred external agent runtime, not source to copy. Verify licenses and provenance before executing or importing any upstream code. Use isolated clones outside this repository and a network-restricted build environment. Produce reproducible evidence, a candidate comparison, dependency inventory, risk register, and an ADR proposal recommending one baseline or a clean implementation if justified. Do not select a baseline silently, create production code, publish a fork, or modify unrelated projects. Keep all documentation and source comments in English. Report what you actually verified, what failed, and what remains untested. Stop at the M0 approval gate.

## Initial deliverables

- `docs/research/baseline-report.md`: dated, revision-pinned comparison, including shortcomings and evidence paths.
- `docs/research/dependency-inventory.md`: direct and transitive dependency evidence, licensing and build-time execution surfaces.
- `docs/research/infinity-report.md`: separate assessment of the external runtime and its embedding contract.
- `docs/research/risk-register.md`: severity, exposure, mitigation and owner for each finding.
- `docs/adr/0004-baseline-selection.md`: proposed decision, alternatives and reasons.
- `plans/status.md`: update actual progress and blockers.

Use the research template in `templates/audit-report.md`. If time or token budget is limited, complete one candidate at a time with consistent evidence and save results before proceeding. Do not treat marketing descriptions as source audit findings.

## Owner checkpoint

The owner reviews the M0 recommendation before any framework source import, license decision, irreversible publication or public API commitment. A brief report should identify the recommended baseline, top risks, missing features, estimated maintenance burden and concrete next step.
