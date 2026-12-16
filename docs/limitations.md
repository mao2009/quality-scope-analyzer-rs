# Limitations

The MVP deliberately stops at deterministic, observable facts.

## Not detected

- **AI slop / unnecessary code.** No semantic judgment, no LLM scoring.
- **General test weakening.** Deleting an assertion, loosening an expected
  value or adding `#[ignore]` is not detected by this tool. A required check
  that fails or is skipped is detected, but a check that still passes after
  being weakened is not.
- **Dependency necessity.** Only manifest file changes are detected, not the
  dependency they add or whether it is justified.
- **Forged evidence or approval.** Authenticity is an external concern; see
  [trust-boundary.md](trust-boundary.md).
- **Agent control.** The CLI cannot start, stop or prevent an AI agent.

## Input handling details

- **Binary files** are reported with unknown line counts and always require
  approval; they are never counted as zero lines. The line budget is
  therefore never silently satisfied by a binary change.
- **Non-UTF-8 paths** are rejected (`QSA-GIT-003`) rather than lossily
  converted.
- **Case sensitivity**: matching is case-sensitive on every platform, even if
  the filesystem is not. A path whose case differs from the contract does not
  match.
- **Submodules, symlinks, LFS pointers and file modes** are reported by Git as
  ordinary diff entries; no special semantics are applied. A type change is
  scoped at its path. Content behind a submodule or LFS pointer is not
  analyzed.
- **Merge commits**: the diff is exactly `git diff <base> <head>`, so it is the
  net tree difference between the two commits, not per-commit history.
- **Git version**: the adapter uses `git rev-parse --end-of-options`, which
  needs Git 2.24 or newer.
- **Shallow clones**: a missing base commit is an error; fetch the base first.
- **Working tree**: only read-only Git commands are used. Uncommitted changes
  are not part of the diff and are never modified.

## Policy limits

- Budgets are contract data. A budget excess requests approval; it does not
  prove low quality.
- Forbidden paths always win, but an owner-approved contract change can still
  widen the scope. Preventing that is a review/branch-protection concern, not
  something the CLI decides.
- The contract's own trustworthiness is external to the CLI.
