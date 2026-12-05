# Model-driven administration

## Goal

Register an entity once and get a useful, protected management UI without writing bespoke CRUD endpoints or frontend components. Borrow Django Admin's design ideas, not necessarily its implementation. Admin is optional, self-hosted and ships with Mira.

## Registration and metadata

Use explicit opt-in registration for each model. No automatic exposure of all database tables. A model descriptor defines field types, visible/list/search/filter/sort fields, editable fields, validators, relationships, sensitive fields, read-only fields and actions. Prefer typed metadata and compile-time validation where feasible. Rust has no general runtime reflection; derive macros, generated metadata or explicit descriptors are possible after baseline selection.

M3-01 provides [`AdminRegistry` and explicit descriptors](../../crates/mira-admin/src/lib.rs).
Applications declare field exposure and capabilities separately, then register the model
at startup. Request code resolves registered models by slug and field names by capability.
A relation target can be looked up only through its own registered slug.

## P0 functionality

- Authenticated model index, list and detail views; create/update/delete with confirmation. Require a completed second factor for administrator sessions by default, including for the first administrator. [User authentication](web-foundations.md#user-authentication)
- Server-side pagination, allowlisted sort/search/filter, generated forms with type validation and actionable errors.
- Read-only and sensitive fields enforced on the server; password hashes, tokens and secrets excluded entirely by default.
- Model/action/record-level authorization using the normal application policy. Require CSRF protection for session-authenticated mutations. No default admin user or credentials.
- Write through ordinary model validation, hooks and transaction services. Do not bypass application invariants with raw SQL. Respect tenant predicates if the application defines them.
- Audit mutation metadata with principal, resource, action, time, outcome and correlation ID. Redact sensitive values; configurable retention. Fail safely if a required audit write cannot be committed.
- Secure escaping, content security policy, bounded query cost, explicit upload limits and no untrusted template evaluation. The [proposed UI strategy](../adr/0005-admin-ui-strategy.md) recommends starting with server-rendered HTML and is pending owner approval.

## P1 functionality

Relations with bounded lookups, custom registered actions, bulk updates, export, optimistic concurrency, richer permissions, and optional admin views for users, jobs, workflows and agents. Exports and bulk actions require explicit authorization and resource limits. Agent admin views may expose state, events, budget and approval controls, but not secrets or unrestricted prompts/tool outputs.

## Test matrix

Use two principals with different permissions plus unauthenticated requests. Test IDOR/cross-scope access, field tampering, mass assignment, CSRF, stored/reflected XSS, injection via sort/filter, oversized queries, sensitive data redaction, duplicate submissions, stale edits and rollback. Verify a model added to an example application appears automatically only after explicit registration. Test accessibility and keyboard navigation. The server remains the security boundary regardless of UI behavior.
