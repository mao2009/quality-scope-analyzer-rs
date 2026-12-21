# Trust boundary

`quality-scope` is a **consistency checker**, not an enforcement point. It can
prove that a set of inputs agree with each other. It cannot prove who produced
those inputs, and it cannot stop an AI agent from running.

## What the CLI actually verifies

- The contract parses, validates and has a supported schema version.
- Every changed path (including both rename endpoints) is inside the allowed
  scope and outside forbidden paths.
- Changed-file/added-line/deleted-line budgets, dependency-manifest changes,
  binary changes and contract approval policy.
- Evidence pins the exact candidate HEAD and the exact contract digest, and
  each required check has status `pass`.
- An approval, when present, pins the exact candidate HEAD and contract
  digest. An approval for another HEAD is never inherited.

## What the CLI cannot verify

- **Who produced evidence.** A JSON file with `"status": "pass"` is a claim,
  not proof that the check ran.
- **Who approved.** `--approved-by` and `authenticated` are recorded text and
  booleans. The CLI has no identity provider.
- **That the contract or tool is the trusted one.** A candidate branch can
  edit the contract, the analyzer source, the CI workflow or the evidence.
- **Semantic quality.** It does not detect AI slop, unnecessary code or
  general test weakening.
- **Dependency semantics.** It detects manifest file changes, not what
  dependency was added or whether it is needed.
- **That an agent stops.** Nothing here executes or terminates an agent.
- **That a previous report, convergence record or final-review HEAD is
  authentic.** `--previous-report`, `--convergence-record` and
  `--final-review-head` are consistency inputs. A candidate can write them,
  omit a round or claim a review HEAD. Keep them in a trusted artifact store
  and let CI pass them, not the candidate branch.

## Threat model and required external controls

| Threat | CLI result | Required external control |
| --- | --- | --- |
| Candidate widens `allowed_paths` | Trusts the contract it is given | CI must load the contract from the protected base commit; review contract changes |
| Candidate raises budgets | Same | Same |
| Candidate forges evidence | Trusts well-formed evidence | Evidence from a trusted check workflow; artifact provenance; protected CI |
| Candidate forges approval | Trusts a matching record | Protected environment / external approval system; do not accept candidate artifacts |
| Candidate edits the analyzer | The edited binary reports what it reports | Build the tool from a pinned trusted revision; branch protection |
| Candidate edits the gate workflow | Same | Workflows from protected branches; required checks; environment protection |
| HEAD changes after approval | `APPROVAL_STALE` | Re-review and re-approval |
| Evidence from an older HEAD | `EVIDENCE_STALE` | Rerun checks |
| HEAD changes after the final review | `QSA-REVIEW-001` / `NOT_READY` | Re-run the independent review on the new HEAD |
| Transferred finding is still blocking, or target is unapproved | `QSA-FOLLOWUP-004` / `QSA-FOLLOWUP-003` | Owner decides; never auto-waive |
| Change after release freeze | `QSA-FREEZE-001` | Revert, or get an owner-approved contract exception |

## Recommended layering

1. Protected `main` with required status checks.
2. A gate workflow whose contract comes from the PR **base** SHA.
3. Evidence produced by a workflow that runs trusted code, not candidate code.
4. Approval recorded by a protected environment or an external system.
5. `quality-scope converge` as an additional consistency check inside that
   gate, not as the gate itself.
6. Human owner approval before merge.

## Bootstrap caveat

On the very first contract introduction there is no trusted base contract. A
bootstrap run can only use the candidate contract, and that is **not** a
safety guarantee. Treat the first contract as owner-reviewed and merge it
before relying on the gate.

## `authenticated` flag

`quality-scope approve` emits `"authenticated": false`. Setting it to `true`
by hand changes nothing unless an external system actually verified the
approver. The report prints `(UNAUTHENTICATED; enforce approval externally)`
when the flag is false.
