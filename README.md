# Mira

**A Rust web framework for self-hosted applications.**

[![CI status on main](https://github.com/compfaculty/Mira/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/compfaculty/Mira/actions/workflows/ci.yml?query=branch%3Amain)
[![Core line coverage snapshot 100%](.github/badges/coverage.svg)](plans/status.md#mira-core-coverage-snapshot)
[![Rust 1.100.0](.github/badges/rust.svg)](rust-toolchain.toml)
[![Development milestone M1](.github/badges/milestone.svg)](plans/status.md)

[Quickstart](#quickstart) · [Development](#development) · [Architecture](docs/03-architecture.md) · [Roadmap](plans/roadmap.md)

Mira aims to bring routing, persistence, authentication, administration, and background execution into one Rust framework. AI agents are planned as an optional runtime profile.

> [!NOTE]
> Mira is in early development. The Axum HTTP core and reference app work today. Integration with the approved SurrealDB baseline is planned for M2. [Baseline decision](docs/adr/0004-baseline-selection.md)

## Quickstart

From the repository root, run the reference app with Rustup. The workspace pins the Rust toolchain.

```sh
cargo run --locked -p mira-reference-app
```

In another terminal, check process liveness over loopback.

```sh
curl --fail http://127.0.0.1:3000/healthz
```

The endpoint returns `ok`.

## Development

CI checks formatting, runs Clippy with warnings denied, and runs locked workspace tests on Ubuntu. Run the same checks locally.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The [coverage snapshot](plans/status.md#mira-core-coverage-snapshot) measures the core library at the M1 baseline. See the [quality and release gates](docs/05-quality.md) for the broader verification plan.

## Project documentation

- **Design** · [Vision](docs/01-vision.md), [requirements](docs/02-requirements.md), [architecture](docs/03-architecture.md), and [decision records](docs/adr/README.md)
- **Specifications** · [Web foundations](docs/specs/web-foundations.md), [admin](docs/specs/admin.md), and [jobs, workflows, and agents](docs/specs/execution.md)
- **Project status** · [Current status](plans/status.md), [roadmap](plans/roadmap.md), and [backlog](plans/backlog.md)
- **Engineering** · [Security](docs/04-security.md), [developer experience](docs/06-developer-experience.md), and [governance](docs/07-governance.md)
- **Research** · [Baseline audit](docs/research/baseline-audit.md), [M0 findings](docs/research/baseline-report.md), [Infinity evaluation](docs/research/infinity-evaluation.md), and [sources](docs/research/sources.md)
- **Repository guidance** · [Agent instructions](AGENTS.md) and [original research prompt](START_HERE.md)
