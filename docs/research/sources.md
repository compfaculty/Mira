# Primary research entry points

Checked entry points for planning on 2026-12-02; this is not a source audit or proof of current release versions. During M0, record exact commit/tag, retrieval time, file paths and test evidence. Use official sources for material facts; do not treat community claims as verified defects.

## Candidate frameworks

- Loco: https://loco.rs/ and https://github.com/loco-rs/loco
- Cot: https://cot.rs/ and https://github.com/cot-rs/cot
- Official Laravel Rust announcement: https://laravel.com/blog/introducing-laravel-for-rust — follow its official documentation/repository links; avoid unrelated Laravel-shaped projects.
- Reinhardt: verify canonical source repository, package and website identity during M0; no URL is assumed here.
- Axum comparator: https://github.com/tokio-rs/axum (verify chosen revision during M0).

## Database

- SurrealDB documentation: https://surrealdb.com/docs
- Official SurrealDB source: https://github.com/surrealdb/surrealdb
- PostgreSQL comparator: https://www.postgresql.org/docs/17/

## Infinity

- https://infinity.hydro.run/
- https://infinity.hydro.run/docs/infinity-runtime/overview/
- https://github.com/hydro-project/infinity
- https://aws.amazon.com/blogs/opensource/introducing-infinity-a-runtime-for-extreme-agent-concurrency/

The official materials describe Infinity as a Hydro collaboration involving AWS and UC Berkeley, with an embeddable Rust runtime and a suspend/resume approach. Verify the specific implementation and guarantees. Do not rely on developer-published concurrency benchmarks without matching their workload.

## Supply chain and design references

- Cargo vendor: https://doc.rust-lang.org/cargo/commands/cargo-vendor.html
- Cargo vet: https://mozilla.github.io/cargo-vet/
- RustSec: https://rustsec.org/
- Cargo deny: https://github.com/EmbarkStudios/cargo-deny
- Django documentation (admin design inspiration): https://docs.djangoproject.com/
- OWASP ASVS: https://owasp.org/www-project-application-security-verification-standard/
- OWASP cheat sheets: https://cheatsheetseries.owasp.org/

These links are reference starting points. Not every linked document or tool was inspected in this planning session. Verify relevant versions, licenses and implementation details during the audit.
