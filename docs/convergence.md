# Convergence rounds, follow-ups and release freeze

This document describes the convergence-history analysis added for the
OpenDumper feedback (QS-F01..F08). Every input is explicit structured JSON or a
contract field. The analyzer never decides that a finding is "minor", never
infers severity and never parses review prose.

## Round history (`--previous-report`)

`--previous-report <FILE>` may be repeated (oldest first). Each file is a
machine-readable report from an earlier round, as emitted by
`quality-scope ... --format json`.

- Only `schema_version`, `diagnostics` and the optional `findings` array are
  read. Unknown fields are ignored, so a newer report is still readable.
- Every v1 report is accepted. Reports without `findings` are mapped from their
  diagnostics; a stored finding id is re-derived from its stable fields and
  rejected if it does not match.
- The round count is `previous reports + 1`.

Finding identity is a SHA-256 over **stable fields only**:

```
finding_id = sha256("quality-scope-finding-v1", rule_id, target, sorted(evidence/check ids))
```

`target` is the path (empty for a repository-wide finding) and `evidence`
contains check ids or contract fields. Messages, reasons and actions are never
part of the identity, so rewording a message does not create a new finding.

| Field | Meaning |
| --- | --- |
| `initial_findings` | Unique findings in the first round (or the current round when there is no history). |
| `resolved` | Ids seen in a previous round and absent now. |
| `unresolved` | Unique ids in the current round. |
| `recurring` | Current ids that appeared in any previous round. |
| `new_findings` | Current ids that never appeared before (0 when there is no history). |
| `duplicate` | Raw findings minus unique ids, summed over rounds. |

## Severity and the MINOR-churn signal

Severity is taken verbatim from the diagnostic:

- `error` = merge blocker (QS "MERGE_BLOCKER");
- `warning` = major (blocking unless approved or dispositioned);
- `info` = minor (non-blocking).

`severity_trend` contains the delta of each severity count against the previous
round and a direction: `improving` when errors (then warnings) decrease,
`worsening` when they increase, otherwise `stable`.

`minor_churn` is `true` when the findings changed since the previous round and
every changed finding is non-blocking: an `info`, or a `warning` with a valid
transfer/residual-risk record. It is a signal, not a quality judgment.

## Follow-ups and residual risk (`--convergence-record`)

Follow-up transfers and owner-approved residual risks live in a separate
versioned JSON record (`schemas/convergence-record.schema.json`):

```json
{
  "schema_version": 1,
  "head_sha": "<full commit id>",
  "contract_digest": "sha256:<digest>",
  "follow_ups": [
    {
      "finding_id": "qsf-...",
      "disposition": "transferred",
      "owner": "team",
      "reason": "scheduled for the next release",
      "target_issue": "6",
      "expires_at": "optional-text",
      "head_sha": "<full commit id>",
      "contract_digest": "sha256:<digest>"
    }
  ],
  "residual_risks": [
    {
      "finding_id": "qsf-...",
      "approval_id": "APV-1",
      "scope": "release-0.2",
      "approved_by": "owner",
      "reason": "accepted residual risk",
      "head_sha": "<full commit id>",
      "contract_digest": "sha256:<digest>"
    }
  ]
}
```

Rules:

- The record, each follow-up and each residual risk must pin the current HEAD
  and contract digest. A per-entry pin is checked too: a disposition copied
  from an older record is `QSA-FOLLOWUP-002` (stale) and is rejected, even if
  the record-level pin matches.
- A transfer must reference a finding id that exists in the current round
  (`QSA-FOLLOWUP-001`), with a non-empty owner, reason and target issue.
- A transfer cannot move a blocking (`error`) finding (`QSA-FOLLOWUP-004`).
- When `follow_ups.allowed_targets` is non-empty, the target must be listed
  (`QSA-FOLLOWUP-003`).
- `disposition` is only `transferred` or `accepted`; anything else is a parse
  error. There is no "waived" disposition. A `transferred` follow-up increments
  `follow_up_transfers`; an `accepted` follow-up is accounted as residual risk
  (`residual_risks` and `accepted_residual_risks`) and is not counted as a
  transfer.
- A residual risk is recorded with its approval id and scope. It never
  resolves a merge blocker (`QSA-RESIDUAL-002`); a risk aimed at a blocker is
  listed in `rejected_waivers`, never in `accepted_residual_risks`, and is
  never converted to "resolved".
- Expiry (`expires_at`) is recorded but not compared with the wall clock: the
  tool is deterministic and has no notion of "now". Enforce expiry externally.

A valid disposition changes the summary state of that finding from
`APPROVAL_REQUIRED` to `APPROVAL_SATISFIED`. The finding, its severity and its
message stay in the report: nothing is hidden or downgraded.

## Merge decision

`convergence.decision` is `MERGE_READY` only when all of the following hold:

- the underlying report exits 0 after explicit dispositions;
- there is no unresolved merge blocker (`error`);
- there is no unapproved major finding (`warning` without approval,
  transfer or residual risk);
- no freeze escape was detected;
- `--final-review-head`, when supplied, equals the current HEAD;
- no follow-up or residual-risk record was rejected.

## Release freeze

Freeze scope comes from the contract or from `--freeze-since <REV>` (which
enables the freeze even when the contract does not):

```toml
[freeze]
enabled = true
since = "<revision>"          # optional; defaults to the base revision
allowed_paths = ["docs/release-notes/**"]
forbidden_paths = []          # always wins over allowed_paths
```

When the trusted contract defines a freeze period, `--freeze-since` must be
exactly the trusted freeze start commit. Any other commit - ancestor,
descendant or unrelated - is rejected with `QSA-FREEZE-003`, because Git diffs
compare final content: an ancestor start can cancel out a forbidden change that
was made and then reverted. When the contract has no freeze, `--freeze-since`
still enables a CLI-only freeze.

The post-freeze diff (`freeze since..HEAD`, or `base..HEAD` when no `since` is
known) is computed through the read-only Git adapter. Every changed path that
does not match `freeze.allowed_paths`, or that matches `freeze.forbidden_paths`,
is an escape (`QSA-FREEZE-001` / `QSA-FREEZE-002`). An empty `allowed_paths`
means nothing may change. The normal `change.allowed_paths` /
`change.forbidden_paths` semantics are still applied to the whole change.

Escapes are classified deterministically for reporting:

- `docs_only`: under `docs/`, a `docs` component, `*.md`/`*.txt`/`*.rst`/`*.adoc`,
  or a readme/changelog/license file;
- `tests_only`: a `tests`/`test` component, or `test_*`, `*_test.*`,
  `*.test.*`, `*_tests.*`;
- `product_code`: everything else.

The classification describes the path; it does not make an escape acceptable.

## Known follow-ups (documented, not fixed in this round)

- **Identity scheme upgrade (QS5-R05).** Finding ids are `qsf-` + the first
  128 bits of SHA-256 over the stable fields. A future scheme must keep old ids
  readable or be introduced as a new versioned identity.
- **`MERGE_READY` is only a merge decision (QS5-R06).** It is emitted for
  `converge`; a `check` run with freeze options also carries a convergence
  summary, but its decision is not a merge gate.
- **`follow_ups.allowed_targets` default (QS5-R07).** An empty list accepts any
  non-empty target. Set the list explicitly to restrict targets.

## Final review HEAD

`--final-review-head <REV>` is resolved to a full commit id and must equal the
current HEAD before `MERGE_READY`. A mismatch is `QSA-REVIEW-001`
(`EVIDENCE_STALE`): the review is only valid for the exact HEAD it reviewed, so
the HEAD must be re-verified.
