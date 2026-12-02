# Mira

**An independent, batteries-included, AI-native Rust web framework.**

Mira aims to make building a complete Rust web application as straightforward as building one with Django: a conventional project layout, integrated infrastructure, automatic administration, and first-class background execution and AI agents. Applications remain separate from the framework. Mira is not a collection of the owner's application-specific components.

## Status

M0 baseline review, December 2, 2026. The recommended direction is a clean Axum core with SurrealDB as the single default database. Database fixtures, an SDK smoke test, and dependency checks have run in isolation. [ADR 0004](docs/adr/0004-baseline-selection.md) is proposed and awaits owner approval and the recorded adoption gates. Framework implementation and source import are pending. All APIs and module names in this repository are proposals unless explicitly marked otherwise.

## Start here in RustRover

1. Extract the archive and open the `Mira` directory in RustRover. It is intentionally a documentation-only folder until the baseline is selected. If the IDE needs a Cargo project, use the folder view or open the selected workspace later; do not create a dummy implementation merely for IDE recognition.
2. Initialize Git locally (`git init`) if desired. Do not publish anything without owner approval.
3. Open Codex at the repository root, read `AGENTS.md`, and give it the prompt in `START_HERE.md`.
4. Work through baseline audit and proof-of-concept gates before importing code. Keep upstream source clones outside the Mira repository.

## Documentation map

| Document | Purpose |
|---|---|
| [START_HERE.md](START_HERE.md) | First Codex task and working rules |
| [AGENTS.md](AGENTS.md) | Repository-wide mandatory agent instructions |
| [Vision](docs/01-vision.md) | Product intent, conversation decisions and non-goals |
| [Requirements](docs/02-requirements.md) | Feature scope and release criteria |
| [Architecture](docs/03-architecture.md) | Proposed boundaries and dependency direction |
| [Baseline audit](docs/research/baseline-audit.md) | Evidence-based selection of existing Rust code |
| [M0 baseline report](docs/research/baseline-report.md) | Pinned source comparison and database verification |
| [Infinity evaluation](docs/research/infinity-evaluation.md) | External runtime integration and verification |
| [Web foundations specification](docs/specs/web-foundations.md) | Built-in HTTPS and authenticator-app sign-in |
| [Admin specification](docs/specs/admin.md) | Model-driven, secure administration |
| [Execution specification](docs/specs/execution.md) | Jobs, workflows, persistent AI agents |
| [Security](docs/04-security.md) | Threat model and supply-chain policy |
| [Quality](docs/05-quality.md) | Tests, CI, benchmarks and release gates |
| [Developer experience](docs/06-developer-experience.md) | CLI, templates, conventions and documentation |
| [Governance](docs/07-governance.md) | Independent codebase, licensing and update process |
| [Roadmap](plans/roadmap.md) | Milestones and dependencies |
| [Backlog](plans/backlog.md) | Prioritized initial work items |
| [Decision register](docs/adr/README.md) | Accepted and proposed architecture decisions |
| [Sources](docs/research/sources.md) | Primary research entry points |

## Guiding rule

Reuse proven infrastructure. Own the framework-level conventions and public API. Never confuse independence with rewriting the entire Rust ecosystem.
