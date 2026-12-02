# ADR 0003: Built-in model-driven administration

Status: accepted direction; implementation pending. Date: 2026-12-02.

Decision: ship an optional, generic admin module inspired by Django Admin and Cot. Explicitly register models and generate management UI from typed metadata. Implement Mira's own API and authorization boundary rather than importing an unreviewed third-party admin. Integrate with normal validation and persistence.

Alternatives: bespoke admin per application; expose every database table; copy an existing admin implementation without audit. These increase repetitive work or security exposure.

Consequences: metadata, safe CRUD, server-side policy and negative tests are core requirements. UI technology and metadata mechanism remain pending baseline audit. Agent/job/workflow management extends the admin when execution support is ready.
