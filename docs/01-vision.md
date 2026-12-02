# Vision and conversation decisions

## Problem

Rust has excellent low-level and HTTP components, but a complete web application often requires the developer or coding agent to assemble authentication, persistence, migrations, forms, administration, job queues, observability and deployment conventions. Repeating that integration across applications wastes development time and model tokens.

Mira should provide the productivity of Django, Rails or Laravel while preserving Rust's type safety and performance characteristics. Do not infer that a higher-level framework is automatically faster or more secure; validate those qualities.

## Decisions from the design conversation

- The framework is named **Mira**. Public package-name availability and trademark collisions have not been checked.
- Mira is a standalone general-purpose framework; all application-specific ideas, code and integrations belong in their respective applications, not Mira.
- Prefer auditing and adopting a strong existing Rust framework baseline over writing everything from scratch. Loco, Cot, Laravel Rust and Reinhardt are candidates, not a commitment.
- Once a baseline is accepted, maintain an independently controlled codebase. Preserve provenance and licensing. Upstream updates are optional, reviewed inputs, not automatic dependencies on a framework maintainer.
- Build first for the owner's private self-hosted applications. Choose Mira's distribution license when preparing an external release.
- A generated app should include built-in HTTPS and user authentication. Users should be able to enroll a standard authenticator app by scanning a QR code. Operators can bring a certificate or opt into automatic certificates through Let's Encrypt.
- The owner accepts the increased maintenance and bug-detection responsibility. Independence must still be balanced against the cost of auditing and maintaining a large surface.
- Rocket is not a preferred baseline: the conversation identified long gaps in releases and a less complete application-level feature set. This is a historical decision rationale, not a fresh audit of Rocket. Release cadence is a signal, not a universal pass/fail rule. Revalidate material claims if revisiting this decision.
- A model-driven administrative UI inspired by Django Admin and Cot is a core differentiator. Implement our own generic admin API; do not copy admin code merely because its feature list is attractive.
- AI agents are first-class application components, alongside jobs and workflows. The runtime is optional at build and deployment time; non-AI apps require no provider account or model calls.
- Prefer Infinity as an external runtime dependency, integrated via a Mira-owned boundary, rather than copying its code. Its institutional backing is a positive signal, not a guarantee of long-term support. Validate embedding, self-hosting and recovery.
- Trust established infrastructure selectively. Pin and audit code and dependencies even when backed by major organizations. No mandatory cloud service or hidden telemetry.
- Use opinionated conventions, generators, tests and clear documentation for both humans and coding agents. Measure the actual time and token savings rather than inventing estimates.

## Non-goals

No programming language, HTTP protocol stack, database engine, LLM, general-purpose distributed scheduler, custom cryptographic primitives or competing AI coding agent. No application-specific CRM, job search, finance or personal assistant logic. No multi-provider feature parity or plugin marketplace in the first release. No obligation to support every database, frontend framework or deployment environment.

## Success

A developer can scaffold a secure database-backed service with authentication, CRUD, automatic admin and a background task using a documented convention. An optional agent profile adds a persistent agent without requiring a separate application-specific orchestration system. Builds are reproducible in a controlled environment; public APIs and dependency changes are documented. New applications require less custom glue than a comparable bare Axum stack.
