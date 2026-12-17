# CI integration

The goal is that a candidate branch cannot weaken its own policy or forge the
inputs the gate consumes. The CLI only checks consistency; CI and branch
protection enforce it.

## Components

| Input | Trusted source |
| --- | --- |
| Contract | `quality-scope.toml` from the protected base commit |
| Evidence | A trusted check workflow (not candidate code), pinned to HEAD and contract digest |
| Approval | Protected environment or external approval system |
| Tool | `quality-scope` built from a pinned trusted revision |

## Gate steps

```sh
BASE="${{ github.event.pull_request.base.sha }}"
HEAD="${{ github.event.pull_request.head.sha }}"

# 1. Trusted contract from the base commit, never the candidate.
git show "$BASE:quality-scope.toml" > .trusted/quality-scope.toml

# 2. Evidence produced by the trusted check workflow for this HEAD/contract.
#    (Downloaded artifact; do not generate it in the candidate job.)

# 3. Approval from a protected environment / external approval system.

# The candidate contract is only compared; the trusted one is the policy.
git show "$HEAD:quality-scope.toml" > .trusted/candidate-quality-scope.toml

quality-scope \
  --contract .trusted/candidate-quality-scope.toml \
  --format json \
  converge \
  --base "$BASE" \
  --head "$HEAD" \
  --evidence .trusted/evidence/evidence.json \
  --approval .trusted/approval/approval.json \
  --trusted-contract .trusted/quality-scope.toml
```

A complete example is in
[`examples/ci/quality-scope-gate.yml`](../examples/ci/quality-scope-gate.yml).

## Producing evidence

The trusted check workflow runs the required checks and writes:

```json
{
  "schema_version": 1,
  "head_sha": "<full 40 or 64 hex HEAD>",
  "contract_digest": "sha256:<digest of the trusted contract>",
  "checks": [
    { "id": "fmt", "status": "pass", "command": "cargo fmt --all -- --check" },
    { "id": "test", "status": "pass", "command": "cargo test --workspace" }
  ]
}
```

Get the digest from the trusted contract:

```sh
quality-scope --contract .trusted/quality-scope.toml contract digest
```

Evidence is only as trustworthy as the workflow that produced it. Prefer a
workflow from the protected branch, and pass it as an artifact rather than
letting the candidate write the file.

## Interpreting the result

| State | Exit | CI action |
| --- | --- | --- |
| `CONVERGENCE_ELIGIBLE` | 0 | Gate satisfied (subject to external approval) |
| `SCOPE_VIOLATION` | 1 | Fail: revert or get an owner-approved contract change |
| `EVIDENCE_MISSING` / `EVIDENCE_STALE` | 1 | Fail: rerun checks on this HEAD |
| `ACCEPTANCE_FAILED` | 1 | Fail: fix the check |
| `INVALID_INPUT` | 2 | Fail: fix the input; never retry until it passes silently |
| `APPROVAL_REQUIRED` / `APPROVAL_STALE` | 3 | Fail until a valid approval exists |

Do not wrap the command in `|| true`, and do not regenerate the contract or
evidence in the same job merely to make it pass.

## Bootstrap

When the base commit has no contract yet, the gate cannot use a trusted
contract. Bootstrap runs are explicitly not a safety guarantee; see
[trust-boundary.md](trust-boundary.md).
