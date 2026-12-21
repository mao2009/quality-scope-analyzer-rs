# Rule IDs

Rule ids are stable and machine-readable. They are never renumbered. A retired
rule is documented as retired and its id is not reused.

| Rule | State | Meaning |
| --- | --- | --- |
| `QSA-CONTRACT-001` | `INVALID_INPUT` | Contract could not be read/parsed/validated. |
| `QSA-CONTRACT-002` | `INVALID_INPUT` | Unsupported contract `schema_version`. |
| `QSA-CONTRACT-003` | `APPROVAL_REQUIRED` | Candidate contract is weaker than the trusted contract (`--trusted-contract`). Never resolved by an unauthenticated approval record. |
| `QSA-GIT-001` | `INVALID_INPUT` | Git repository or command failure. |
| `QSA-GIT-002` | `INVALID_INPUT` | Commit/revision could not be resolved. |
| `QSA-GIT-003` | `INVALID_INPUT` | Malformed, unsupported or non-UTF-8 diff output. |
| `QSA-EVIDENCE-004` | `INVALID_INPUT` | Evidence unreadable, malformed, unsupported schema or duplicate check id. |
| `QSA-APPROVAL-004` | `INVALID_INPUT` | Approval unreadable or malformed. |
| `QSA-SCOPE-001` | `SCOPE_VIOLATION` | Changed path is outside `allowed_paths`. |
| `QSA-SCOPE-002` | `SCOPE_VIOLATION` | Changed path matches `forbidden_paths` (overrides allowed). |
| `QSA-SCOPE-003` | `APPROVAL_REQUIRED` | Dependency manifest changed without permission. |
| `QSA-SCOPE-004` | `APPROVAL_REQUIRED` | Binary change: line counts are unavailable. |
| `QSA-BUDGET-001` | `APPROVAL_REQUIRED` | Changed-file budget exceeded. |
| `QSA-BUDGET-002` | `APPROVAL_REQUIRED` | Added-line budget exceeded. |
| `QSA-BUDGET-003` | `APPROVAL_REQUIRED` | Deleted-line budget exceeded. |
| `QSA-EVIDENCE-001` | `EVIDENCE_MISSING` | A required check has no evidence. |
| `QSA-EVIDENCE-002` | `EVIDENCE_STALE` | Evidence targets a different HEAD. |
| `QSA-EVIDENCE-003` | `EVIDENCE_STALE` | Evidence targets a different contract digest. |
| `QSA-EVIDENCE-005` | `ACCEPTANCE_FAILED` | A required check did not pass. |
| `QSA-APPROVAL-001` | `APPROVAL_REQUIRED` | Approval required (check command, no approval input). |
| `QSA-APPROVAL-002` | `APPROVAL_REQUIRED` | Approval required but no record supplied. |
| `QSA-APPROVAL-003` | `APPROVAL_STALE` | Approval targets a different HEAD (post-approval change). |
| `QSA-APPROVAL-005` | `APPROVAL_STALE` | Approval targets a different contract digest. |

## Convergence, follow-up, freeze and review rules

| Rule | State | Meaning |
| --- | --- | --- |
| `QSA-CONVERGENCE-001` | `INVALID_INPUT` | A previous machine-readable report is unreadable, malformed or unsupported. |
| `QSA-CONVERGENCE-005` | `INVALID_INPUT` | The convergence record (follow-ups / residual risks) is unreadable or malformed. |
| `QSA-FOLLOWUP-001` | `INVALID_INPUT` | A follow-up references an unknown or duplicate finding id. |
| `QSA-FOLLOWUP-002` | `APPROVAL_STALE` | The convergence record, or one follow-up/residual-risk entry, targets a different HEAD or contract digest. |
| `QSA-FOLLOWUP-003` | `APPROVAL_REQUIRED` | The follow-up target is not listed in `follow_ups.allowed_targets`. |
| `QSA-FOLLOWUP-004` | `ACCEPTANCE_FAILED` | A follow-up tried to transfer a blocking finding. |
| `QSA-RESIDUAL-001` | `INVALID_INPUT` | A residual risk references an unknown or duplicate finding id. |
| `QSA-RESIDUAL-002` | `ACCEPTANCE_FAILED` | A residual risk targets a merge blocker. It is rejected (never accepted) and never unblocks. |
| `QSA-FREEZE-001` | `SCOPE_VIOLATION` | A path changed outside the release-freeze scope. |
| `QSA-FREEZE-002` | `SCOPE_VIOLATION` | A `freeze.forbidden_paths` path changed during the freeze. |
| `QSA-FREEZE-003` | `INVALID_INPUT` | `--freeze-since` differs from the trusted contract's freeze start (ancestor, descendant or unrelated). |
| `QSA-REVIEW-001` | `EVIDENCE_STALE` | `--final-review-head` differs from the current HEAD; re-verification is required. |

The convergence report also has a `decision` field: `MERGE_READY` only when the
report exits 0, no merge blocker or unapproved major finding remains, there is
no freeze escape, the final review matches HEAD and no follow-up/residual-risk
record was rejected. `NOT_READY` is never a pass.

## Result states

| State | Exit | Meaning |
| --- | --- | --- |
| `PASS` | 0 | Scope and budgets are satisfied (`check`). |
| `CONVERGENCE_ELIGIBLE` | 0 | Scope, budget, evidence and approval all satisfied (`converge`). |
| `SCOPE_VIOLATION` | 1 | Forbidden or out-of-scope change. |
| `EVIDENCE_MISSING` | 1 | Required check evidence absent. |
| `EVIDENCE_STALE` | 1 | Evidence is for another HEAD or contract. |
| `ACCEPTANCE_FAILED` | 1 | A required check did not pass. |
| `INVALID_INPUT` | 2 | Unreadable/unsupported input. |
| `APPROVAL_REQUIRED` | 3 | A budget/manifest/binary/policy exception needs approval. |
| `APPROVAL_STALE` | 3 | An approval exists but for another HEAD or contract. |
| `APPROVAL_SATISFIED` | 0 | Informational: an approved budget/manifest/binary exception. |

When several diagnostics apply, the summary state is the most severe one.
Authoritative severity order (most severe first), matching `State::rank` and
the report schema enum:

`INVALID_INPUT` > `SCOPE_VIOLATION` > `EVIDENCE_MISSING` > `EVIDENCE_STALE` >
`ACCEPTANCE_FAILED` > `APPROVAL_STALE` > `APPROVAL_REQUIRED` >
`CONVERGENCE_ELIGIBLE` > `APPROVAL_SATISFIED` > `PASS`.

`APPROVAL_SATISFIED` is informational: an approved budget/manifest/binary
exception. The `exit_code` in the report is authoritative.
