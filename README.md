# quality-scope

Deterministic development-scope, change-budget and convergence checker for
AI-assisted software work.

`quality-scope` does not try to guess whether code was written by an AI. It
compares an explicit, versioned development contract with observed Git changes
and machine-readable evidence, and reports where they disagree. The goal is
convergence to *adequate* quality for the declared scope, not maximization of
subjective quality.

Safety, data integrity, security and required checks are never dismissed as
"over-quality".

## What it is

- A contract-driven scope check: allowed/forbidden paths, both rename
  endpoints, deletions, dependency-manifest changes.
- A change-budget check: files, added lines, deleted lines. Excess requests an
  approval; it is not an automatic quality verdict.
- A convergence check: evidence must pin the exact HEAD and contract digest,
  every required check must pass, and an approval is never inherited by a
  different HEAD.
- A deterministic, versioned JSON producer with stable rule ids and
  documented exit codes.

## What it is not

- Not an AI-generated-code detector and not an LLM judge.
- Not a general AST analyzer or an automatic code fixer.
- Not an agent runtime: it cannot start or stop an AI agent.
- Not an authentication system: it checks consistency of evidence and
  approval, not who produced them. See [docs/trust-boundary.md](docs/trust-boundary.md).

## Requirements

- Rust 1.88 or newer (MSRV).
- Git 2.24 or newer.
- Linux, Windows or macOS.

## Build

```sh
cargo build --release
# binary: target/release/quality-scope
```

## Quick start

Create `quality-scope.toml`:

```toml
schema_version = 1

[issue]
id = "1"

[change]
allowed_paths = ["src/**", "Cargo.toml", "Cargo.lock"]
forbidden_paths = ["LICENSE"]
max_changed_files = 20
max_added_lines = 500
max_deleted_lines = 200

[checks]
required = ["test"]
```

Then compare two commits:

```sh
quality-scope --contract quality-scope.toml check \
  --base "$(git rev-parse origin/main)" \
  --head "$(git rev-parse HEAD)"
```

The working tree is never modified; only read-only Git commands are used.

## Commands

| Command | Purpose |
| --- | --- |
| `check --base REV --head REV [--trusted-contract FILE] [--freeze-since REV]` | Scope, forbidden paths, manifests, budgets, freeze scope. |
| `converge --base REV --head REV --evidence FILE [--approval FILE] [--trusted-contract FILE] [--previous-report FILE]... [--convergence-record FILE] [--final-review-head REV] [--freeze-since REV]` | Full acceptance, round-history and merge-readiness decision. |
| `contract validate` | Parse and validate the contract. |
| `contract digest` | Print the SHA-256 digest of the raw contract bytes. |
| `approve --head REV --approved-by NAME` | Emit an **unauthenticated** approval record. |

With `--trusted-contract`, the change is evaluated under the trusted contract
and the `--contract` file is only a candidate: any mechanically detectable
weakening (wider allowed paths, removed forbidden paths, raised budgets,
dropped checks or approval requirements) is `QSA-CONTRACT-003` and requires
owner review. The candidate contract is never used as the policy.

Global options: `--contract PATH`, `--repo PATH`, `--format human|json`.

## Exit codes

| Exit | States |
| --- | --- |
| 0 | `PASS`, `CONVERGENCE_ELIGIBLE` |
| 1 | `SCOPE_VIOLATION`, `EVIDENCE_MISSING`, `EVIDENCE_STALE`, `ACCEPTANCE_FAILED` |
| 2 | `INVALID_INPUT` |
| 3 | `APPROVAL_REQUIRED`, `APPROVAL_STALE` |

States are distinct on purpose: a missing or stale evidence file is never
reported as a pass.

## Evidence and convergence

Evidence is a small JSON document pinned to one HEAD and one contract digest:

```json
{
  "schema_version": 1,
  "head_sha": "<full commit id>",
  "contract_digest": "sha256:<digest>",
  "checks": [
    { "id": "test", "status": "pass", "command": "cargo test --workspace" }
  ]
}
```

```sh
quality-scope --contract quality-scope.toml converge \
  --base "$BASE" --head "$HEAD" \
  --evidence evidence.json --approval approval.json
```

Only `"status": "pass"` satisfies a required check. `fail`, `error` and
`skipped` are acceptance failures.

### Convergence rounds, follow-ups and freeze

Pass earlier machine-readable reports with `--previous-report` (repeatable,
oldest first) to get round counts, resolved/recurring/new/duplicate findings
and a severity trend. Finding identity uses stable fields only (rule id,
target, evidence/check ids), never message prose. `--convergence-record`
supplies follow-up transfers and owner-approved residual risks, and
`--final-review-head` must equal the current HEAD before `MERGE_READY`.
A contract `[freeze]` section (or `--freeze-since`) rejects changes outside
the release-freeze scope. See [docs/convergence.md](docs/convergence.md).

## Trust boundary

The CLI is a consistency checker. A candidate branch can edit its own
contract, evidence or approval; `--trusted-contract` makes contract weakening
visible, but preventing it still requires CI to load the contract from the
protected base commit, evidence from a trusted workflow and approval from a
protected environment or external system. This is documented
in [docs/trust-boundary.md](docs/trust-boundary.md) and
[docs/ci-integration.md](docs/ci-integration.md).

## Workspace

| Crate | Responsibility |
| --- | --- |
| `quality-scope-contract` | Contract model, TOML loader, validation, digest, path matching. |
| `quality-scope-adapter-git` | Read-only Git diff adapter (NUL-delimited parsing). |
| `quality-scope-analyzer` | Deterministic scope/budget/acceptance/convergence engine and reports. |
| `quality-scope-cli` | `quality-scope` CLI, formats and exit codes. |

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# MSRV (if the toolchain is installed)
cargo +1.88 check --workspace --locked
```

## Documentation

- [Contract reference](docs/contract-reference.md)
- [Convergence, follow-ups and freeze](docs/convergence.md)
- [Rule IDs and states](docs/rule-ids.md)
- [Trust boundary](docs/trust-boundary.md)
- [CI integration](docs/ci-integration.md)
- [Limitations](docs/limitations.md)
- [JSON schemas](schemas/)

## License

MIT. See [LICENSE](LICENSE).
