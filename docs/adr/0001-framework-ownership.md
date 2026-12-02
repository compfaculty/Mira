# ADR 0001: Independent framework ownership

Status: accepted product direction. Date: 2026-12-02.

Context: repeated web infrastructure assembly costs time and AI tokens. A third-party framework may stagnate or receive unwanted changes. The owner wants a generic tool, not shared application code.

Decision: audit existing full-stack Rust frameworks, then own an independently controlled baseline and public API. Use vetted lower-level dependencies. Import source only with provenance and license compliance. Keep application code outside Mira.

Alternatives: bare Axum for every app; depend on a full-stack framework unchanged; rewrite the whole stack. The first repeats infrastructure, the second gives less control, the third is excessive. A clean implementation remains a baseline audit comparator.

Consequences: responsibility for security, releases, regression testing and selective upstream integration moves to the owner. Feature scope must be managed to preserve the productivity objective.
