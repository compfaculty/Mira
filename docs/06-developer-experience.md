# Developer experience

Start with [How to use Mira](../START_HERE.md) for runnable examples. This document also describes future tooling.

## Principles

Mira is opinionated: one recommended structure, integrated primitives, straightforward CLI and extension hooks. Optimize for humans and coding agents, not number of configuration knobs. Provide complete, runnable examples, a concise API index, error explanations and upgrade guides.

## CLI surface

`mira new <name> --mira-path <path-to-crates/mira>` generates a standalone Cargo app with Mira liveness on loopback. The development scaffold uses a local checkout while Mira releases are pending. [Quickstart](../README.md#scaffold-a-minimal-app)

### Proposed commands

```text
mira generate model Record
mira generate controller records
mira generate admin Record
mira generate job cleanup
mira generate workflow record_processing
mira generate agent analyst
mira db migrate
mira admin create-user
mira serve
mira worker
mira check
```

Command names in this list are illustrative. Inherit suitable baseline commands where possible. Scaffolding must be deterministic or explicitly versioned, offline-capable once inputs are available, non-destructive by default, and never generate real secrets. `admin create-user` should securely accept credentials without a default password. Provide dry-run/diff for operations that modify files where practical.

## Proposed application layout

```text
my-service/
  Cargo.toml
  config/
  migrations/
  src/
    main.rs
    controllers/
    models/
    services/
    jobs/
    admin/
    workflows/    # optional
    agents/       # optional
    tools/        # optional
  tests/
  AGENTS.md
  README.md
```

Actual layout follows the accepted baseline. Do not create empty modules or copy framework internals into every app. Generated apps remain independent repositories and will depend on a versioned Mira release once available. Provide a minimal API profile and a full app profile. Add agents only when requested. Standard examples use generic entities and fake providers.

The full-app scaffold should provide sign-in, sign-out, QR enrollment, second-factor verification and recovery screens. Document one setup path from local loopback development to a self-hosted HTTPS deployment using a supplied certificate or opt-in Let's Encrypt. Include the first administrator's enrollment flow. [Web foundations](specs/web-foundations.md)

## Agent-facing docs

Generated application AGENTS.md identifies conventions, allowed extension points, migrations, testing and security boundaries. Include exact commands tested against the release, not stale snippets. Keep docs near code and avoid huge context dumps. Provide small recipes for adding a model, permission, job, admin view and agent. Document behavior before building more abstractions.
