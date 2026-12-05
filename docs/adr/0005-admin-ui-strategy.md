# ADR 0005: Admin UI strategy

Status: proposed
Date: 2026-12-06
Owner approval: pending

## Context

[ADR 0003](0003-model-admin.md) establishes an optional, explicitly registered, model-driven admin. The [admin specification](../specs/admin.md) calls for an authenticated model index, list and detail views, search and filters, pagination, and CRUD with confirmation and actionable form errors. It requires that server-side authorization, model validation, and audit apply to every operation regardless of the rendering strategy.

## Decision and scope

Recommend server-rendered HTML with ordinary links and forms, a small set of reviewed Rust rendering functions, and same-origin static CSS. Use zero new dependencies for rendering if the first M3-02 slice can keep HTML construction and contextual escaping in a small, reviewable surface. Use GET for reads, and CSRF-protected POST for mutations with a redirect after success. Require owner approval before starting M3-02.

## Alternatives and trade-offs

- **Server-rendered HTML in Rust.** Supports keyboard navigation, ordinary form submission, and shareable list URLs with a single deployment artifact and no frontend build. The compiler does not check HTML structure or enforce escaping in the right context. Keep markup literals in code, centralize escaping for text and quoted attributes, and construct URLs from known route components with independent URL encoding.
- **Compile-time checked Rust templates.** Retain the same browser, policy, and deployment model and can catch template syntax and context type errors at build time. Readability improves as layouts and reusable fragments grow. Autoescaping still needs verification for each output context, and compile-time checking alone does not cover unsafe URL schemes or raw HTML escapes. A new template engine would require review of its license, transitive dependencies, proc macros, and build-time execution.
- **SPA or JavaScript assets.** Support richer interactions such as responsive relation search and bulk selection, with additional client state, validation feedback, asset deployment, and browser test coverage. A SPA would also require a maintained data API and careful handling of DOM injection, CSRF, and script origins. Adopting npm or prebuilt assets would expand provenance, lockfile, advisory, license, and reproducible build work. The initial forms and lists have no demonstrated need for that cost.

## Evidence (revisions, files, commands, results)

The [admin specification](../specs/admin.md) defines the P0 functionality and adversarial test matrix. [Mira's security policy](../04-security.md) sets expectations for output escaping, CSRF, sessions, dependency review, and frontend asset provenance. This recommendation is a design assessment. M3-02 rendering and browser tests are pending.

## Security, licensing and migration impact

Keep dynamic data out of scripts, styles, event attributes, and raw HTML. Start with a CSP that denies scripts, objects, base URL changes, and framing, and limits styles and form destinations to the same origin. Test HTML escaping independently of CSP. Apply existing admin authentication and completed second-factor checks, model/action/record authorization, tenant predicates, and CSRF at the server boundary. Use the registry's capability allowlists and exclude sensitive fields from projections, forms, errors, and audit data. Preserve model validation, transaction semantics, and audit handling through the ordinary application services.

The proposed first slice uses project-owned markup and CSS. Any external assets or template engine would require provenance, licensing, and dependency review under Mira's security policy. The rendering strategy requires no database migration.

## Consequences and rollback

The first slice would support normal links and forms and require server round trips for validation and updates. Keep rendering behind handlers that use the same validated metadata and application services, so a future template engine can replace the rendering functions without changing policy or persistence. If contextual escaping or markup composition becomes difficult to review, revisit the template option with a small prototype and dependency review before expanding the renderer.

## Acceptance criteria and unresolved questions

- Owner selects the rendering strategy before M3-02 implementation.
- The first implementation demonstrates keyboard navigation, accessible labels and errors, confirmation before deletion, and useful create, update, search, filter, and pagination flows with scripts disabled.
- Tests exercise text and attribute escaping, URL construction, CSP, CSRF, sensitive-field omission, field tampering, and record-level authorization under the [admin test matrix](../specs/admin.md#test-matrix).
- Revisit whether compile-time templates are warranted once the first views establish how much shared markup and escaping logic the renderer needs.
