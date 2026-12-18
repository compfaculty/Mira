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
- Secure escaping, content security policy, bounded query cost, explicit upload limits and no untrusted template evaluation. The [accepted UI strategy](../adr/0005-admin-ui-strategy.md) uses server-rendered HTML and a same-origin stylesheet.

## Server contract

M3-02a adds [`AdminService`](../../crates/mira-admin/src/service.rs) and [validated inputs](../../crates/mira-admin/src/input.rs).
The transport supplies current authenticated identity and a server-owned correlation ID. A model grant and an action scope are required for every operation. Direct record access also requires a record-ID grant before storage is called. Mutation flags are explicit model opt-ins. The store applies tenant and row predicates before pagination and during record access and mutation. A mutation must also enforce scope on the resulting state and authorize referenced relation targets through ordinary application services.

- List input accepts a positive decimal page number or an opaque cursor of up to 256 ASCII letters, digits, underscores, or hyphens. The page size uses the model's configured bounds and a ceiling of 1,000. Offset pagination stops at an offset of 100,000. The adapter validates cursors against the current query and scope and binds search and filter values as data.
- Search text accepts 1 to 256 Unicode scalar values without control characters. An absent search field uses the registered search capability. Sort direction is exactly `asc` or `desc`.
- Create requires every required editable field. Update requires at least one editable field. Values use inclusive descriptor bounds. String fields without a maximum use 4,096 Unicode scalar values or their declared minimum if higher. Strings reject control characters. Timestamps use UTC Gregorian `YYYY-MM-DDTHH:MM:SS[.fraction]Z` with 1 to 9 digits when a fraction is present. Seconds range from 00 to 59 and years from 0001 to 9999. Record and relation IDs are 1 to 128 ASCII letters, digits, underscores, or hyphens with an alphanumeric first character.
- Audit entries store metadata and accepted editable field names. Audit staging failure aborts the mutation transaction. The store commits the model change and audit entry atomically. Scoped not-found, stale, and application-rejected attempts can commit an audit entry with an empty field list. Operations rejected during authorization or validation return before calling the store.

## HTML boundary

M3-02b adds [`AdminHtml`](../../crates/mira-admin/src/html/mod.rs) with a fixed mount such as `/admin`. The application enforces its administrator session and second-factor requirements before dispatch, supplies the trusted `AdminContext` and current session's `CsrfProtector`, and maps `AdminResponse` directly to status, content type, headers, optional Location, and body. It preserves the original URI path, including percent escapes. A record with literal ID `new` has detail path `<mount>/<slug>/%6Eew` because the unescaped path opens the create form.

- The transport limits forms to 64 KiB while buffering the request. The dispatcher checks the same byte cap and a maximum of 256 form pairs. Queries support at most eight pairs and 64 KiB. The parser requires UTF-8 URL-encoded pairs and rejects malformed escapes. Duplicate query keys are rejected. The form parser preserves field duplicates through mutation validation.
- Each POST requires exactly one nonempty verified `_csrf` field. The session adapter supplies an unpredictable token and uses constant-time comparison or an authenticated token verifier bound to the session and principal. The dispatcher checks the token before using the registry, policy, or store.
- The renderer escapes text and quoted attributes and percent-encodes list URL parameters. HTML responses have a deny-by-default CSP, `no-store`, `nosniff`, and `no-referrer`. Styles are served at `<mount>/assets/admin.css`.
- List links retain validated search, filter, and sort options. Pagination accepts a decimal page or `page=cursor%3A<token>`. A full offset page without a cursor offers the next offset up to the server limit. A cursor page provides forward navigation if the adapter supplies the next cursor and a link to restart from the first page.
- Record links check the policy's action and record-ID grants and probe each relevant scope through `AdminStore::read`. A list can make up to three scoped reads per row. The reference profile caps list pages at 20 rows and limits overall GET dispatch to two seconds. The edit projection uses `AdminStore::read_for_edit`, which applies both read and update scopes in the same operation and returns the union of exposed Detail, ReadOnly, and Editable fields. Store adapters opt in to the edit projection by implementing this method. `AdminValue` converts only projected values to plain text and canonical form values.
- Blank optional controls submit an empty string when the descriptor accepts it. Otherwise they are omitted after the field name and uniqueness checks, leaving existing values in place on update. Field validation returns 422 with a linked error summary and preserves individually valid, non-duplicate editable values. Successful writes return 303 to the list.

## Reference app

M3-02c mounts GET, HEAD, and POST through the reference app's Host and Origin policy. It requires a current administrator grant and a completed second-factor session. POST bodies are capped at 64 KiB with a five-second read deadline. The app revalidates the administrator after buffering a form. A process-local HMAC key binds the form token to the authenticated principal and the transport-specific session digest. Restarting the server requires reloading open forms.

The TOTP reference and generated apps register only `mira_item`. The adapter applies owner equality before listing and to the target of every read and mutation. It takes titles through the existing trimmed 1–100 character validator, derives ownership from the current principal, and provides no owner field in the form. The admin excludes legacy keys outside its record-ID format. List search uses a literal substring, filtering uses title equality, and sort uses a fixed title ordering with an ID tie-breaker. The generated default and reference default feature graphs omit the admin and database crates.

Migration 0010 adds the owner index and an append-only `mira_admin_audit` table. SurrealDB suppresses create results without SELECT permission, so a synchronous event writes a receipt containing only the random audit ID. The adapter consumes the exact receipt inside the same transaction before committing. A denied insert, failed constraint, or missing receipt aborts both mutation and audit. Runtime credentials can consume receipts and cannot create them directly or read, update, or delete audit entries. Rejected and scoped-missing attempts can commit audit-only records with empty field lists. A database commit conflict returns 409 and rolls back both writes. The UI has no edit-version precondition, so submitting an older form can overwrite a newer committed title.

Run [the mounted HTTP suite](../../python/mira_tools/integration/reference/admin_crud_http.py) with a disposable SurrealDB 4.0.1 server binary and a TOTP-enabled app binary. It provisions fresh and 0009-upgraded databases, verifies idempotence, and tests HTTP denials, stored and reflected escaping, audit permissions, and rollback.

## P1 functionality

Relations with bounded lookups, custom registered actions, bulk updates, export, optimistic concurrency, richer permissions, and optional admin views for users, jobs, workflows and agents. Exports and bulk actions require explicit authorization and resource limits. Agent admin views may expose state, events, budget and approval controls, but not secrets or unrestricted prompts/tool outputs.

## Test matrix

Use two principals with different permissions plus unauthenticated requests. Test IDOR/cross-scope access, field tampering, mass assignment, CSRF, stored/reflected XSS, injection via sort/filter, oversized queries, sensitive data redaction, duplicate submissions, stale edits and rollback. Verify a model added to an example application appears automatically only after explicit registration. Test accessibility and keyboard navigation. The server remains the security boundary regardless of UI behavior.
