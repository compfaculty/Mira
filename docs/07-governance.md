# Ownership, upstream and releases

## Independent framework

After baseline approval, import the reviewed source at an exact revision with original copyright, license and notices. Preserve provenance and required attribution. Retain an upstream remote or immutable reference for inspection, not an automatic update mechanism. Mira's codebase and release decisions are controlled by the owner. Do not copy other frameworks' code merely to combine features; use architectural ideas and original implementation unless separate licensed import is approved.

## Git model (proposed)

`main` contains reviewed Mira code. Use `feature/*`, `fix/*`, `security/*`, `research/*` and `upstream/*` as needed. Create immutable release tags and record baseline SHA. Preserve upstream history if practical; otherwise retain a complete origin and import manifest. Keep upstream-only snapshots outside the active release branch. No automatic merge of upstream changes. For parallel agents, assign disjoint tasks and separate worktrees; require review and integration tests before merge.

## Updates

Periodically inspect upstream release notes, security advisories and relevant issue fixes. Selectively cherry-pick or reimplement reviewed improvements; record source commits, conflict resolution and tests. Do not fix all upstream issues indiscriminately. Track patch divergence and costs. Security-relevant changes get priority. No dependency update based only on trust in a brand.

## License and identity

Do not invent a project license before the chosen baseline and dependency compatibility are reviewed. Keep the planning archive private until the owner chooses distribution policy. Verify Mira's public crate/package names, domain and trademark conflicts before publication; the internal project name is fixed by the owner, public namespace is not. Preserve applicable notices and source obligations for copied code and assets. Record decisions in ADRs; seek legal review if obligations are unclear.

## Versioning

Use pre-1.0 versions for experiments and document changes. Define a stable public API and upgrade policy before 1.0. Never claim compatibility based solely on SemVer. Store DB and workflow state migrations and rollback/recovery notes. Generated apps should pin a tested release and maintain their own lockfiles. Keep deprecated API transitions explicit.
