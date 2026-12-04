# Mira

**An independent, batteries-included, AI-native Rust web framework.**

Mira aims to make building a complete Rust web application as straightforward as building one with Django: a conventional project layout, integrated infrastructure, automatic administration, and first-class background execution and AI agents. Applications remain separate from the framework. Mira is not a collection of the owner's application-specific components.

## Status

M1 is underway. The owner approved a clean Axum core and the verified patched SurrealDB 4.0.1 Linux ARM64 build for private self-hosting. The workspace contains the HTTP core and a reference app. The database integration is planned for M2. [ADR 0004](docs/adr/0004-baseline-selection.md)

## Run the reference app

Open the repository root in RustRover or start the app from a shell with Rustup. The workspace pins Rust 1.100.0.

```sh
cargo run --locked -p mira-reference-app
```

In another shell, call `curl --fail http://127.0.0.1:3000/healthz`. The endpoint returns `ok` when the process can serve requests. It measures process liveness only.

## Local checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --doc --locked
```

## Documentation map

| Document | Purpose |
|---|---|
| [START_HERE.md](START_HERE.md) | Original M0 research prompt |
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
