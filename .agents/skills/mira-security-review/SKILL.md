---
name: mira-security-review
description: Independently review Mira code, dependency updates, authorization, and agent execution boundaries.
---

# Review procedure

Read AGENTS.md, docs/04-security.md and relevant specs. Review actual diff and dependency graph independently of implementer claims. Identify trust boundaries and failure paths; check auth, input validation, secrets, concurrency, audit integrity, build-time execution and tool capabilities. Use isolated tests and synthetic fixtures. Report findings with severity, exact evidence, reproduction in the test environment and mitigation. Distinguish confirmed defect, plausible risk and unknown. Re-test fixes; do not approve a release merely because scanners pass. Update risk register and status; escalate blocking findings to owner.
