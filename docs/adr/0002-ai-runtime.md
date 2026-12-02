# ADR 0002: Optional AI runtime dependency

Status: accepted direction; implementation pending. Date: 2026-12-02.

Decision: AI agents are first-class but optional. Prefer Infinity as an upstream dependency behind a Mira-owned runtime interface; do not fork or copy its implementation. Evaluate pinned code and self-hosted behavior first. No mandatory cloud provider, model calls or AI dependencies in a non-AI application.

Alternatives: custom agent runtime now; unconditional dependency; no built-in orchestration. Custom runtime is costly; unconditional dependency burdens ordinary apps; external-only orchestration loses integrated developer experience.

Consequences: adapter and conformance tests are needed; state migration may be runtime-specific; institutional backing is not a support guarantee. If required semantics cannot be validated, defer integration and document blockers.
