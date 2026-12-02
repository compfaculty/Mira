# Developer experience

## Principles

Mira is opinionated: one recommended structure, integrated primitives, straightforward CLI and extension hooks. Optimize for humans and coding agents, not number of configuration knobs. Provide complete, runnable examples, a concise API index, error explanations and upgrade guides.

## Proposed CLI surface

```text
mira new my-service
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

Names are illustrative, not actual executable commands. Inherit suitable baseline commands where possible. Scaffolding must be deterministic or explicitly versioned, offline-capable once inputs are available, non-destructive by default, and never generate real secrets. `admin create-user` should securely accept credentials; no default password. Provide dry-run/diff for operations that modify files where practical.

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

Actual layout follows accepted baseline. Do not create empty modules or copy framework internals into every app. Generated apps depend on a versioned Mira release and remain independent repositories. Provide a minimal API profile and a full app profile; add agents only when requested. Standard examples use generic entities and fake providers.

The full-app scaffold should provide sign-in, sign-out, QR enrollment, second-factor verification and recovery screens. Document one setup path from local loopback development to a self-hosted HTTPS deployment using a supplied certificate or opt-in Let's Encrypt. Include the first administrator's enrollment flow. [Web foundations](specs/web-foundations.md)

## Agent-facing docs

Generated application AGENTS.md identifies conventions, allowed extension points, migrations, testing and security boundaries. Include exact commands tested against the release, not stale snippets. Keep docs near code and avoid huge context dumps. Provide small recipes for adding a model, permission, job, admin view and agent. Document behavior before building more abstractions.
