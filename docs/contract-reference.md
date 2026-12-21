# Contract reference

The development contract is a TOML file (conventionally `quality-scope.toml`)
declared by `schema_version = 1`. The contract is the only source of scope,
budget and acceptance policy. Thresholds are never hard-coded in the analyzer.

Parsing is fail-closed. Unknown fields (including typos), missing required
fields, unsupported schema versions, invalid globs, empty required lists and
duplicate check ids are errors (`QSA-CONTRACT-001` / `QSA-CONTRACT-002`), never
silently defaulted.

## Example

```toml
schema_version = 1

[issue]
id = "1"
repository = "mao2009/quality-scope-analyzer-rs"
url = "https://github.com/mao2009/quality-scope-analyzer-rs/issues/1"

[change]
allowed_paths = ["crates/**", "docs/**", "Cargo.toml", "Cargo.lock"]
forbidden_paths = ["LICENSE"]
allow_dependency_manifest_changes = false
dependency_manifests = ["**/Cargo.toml", "**/Cargo.lock"]
max_changed_files = 40
max_added_lines = 3000
max_deleted_lines = 1000

[checks]
required = ["fmt", "clippy", "test"]

[convergence]
require_approval = false

[approval]
required = false
```

## `issue`

| field | required | meaning |
| --- | --- | --- |
| `id` | yes | Issue identifier. Must not be empty. |
| `repository` | no | Informational repository name. |
| `url` | no | Informational Issue URL. |

## `change`

| field | required | default | meaning |
| --- | --- | --- | --- |
| `allowed_paths` | yes | - | Globs that may change. Must contain at least one entry. |
| `forbidden_paths` | no | `[]` | Globs that may never change. **Forbidden wins over allowed.** |
| `allow_dependency_manifest_changes` | no | `false` | Whether manifest changes are permitted without approval. |
| `dependency_manifests` | no | common manifests, each as `**/<name>` | Globs identifying dependency manifests. Defaults match at any depth, including the repository root. |
| `max_changed_files` | yes | - | Maximum number of changed files. |
| `max_added_lines` | yes | - | Maximum added lines. |
| `max_deleted_lines` | yes | - | Maximum deleted lines. |

Budgets are inclusive limits (`actual > max` is an excess). Exceeding a budget
produces `APPROVAL_REQUIRED`, not an automatic quality verdict.

### Path semantics

- Paths are repository-relative, POSIX (`/`) separated, as reported by
  `git diff -z`.
- Matching is always **case-sensitive**, so Linux, macOS and Windows agree.
- `*` and `?` do not cross `/`; use `**` for a directory tree. `crates/**`
  matches `crates/lib.rs` and `crates/a/lib.rs`.
- Patterns cannot be absolute, contain `\`, `.`/`..` components, NUL, empty
  components, or end with `/`.
- A rename is checked at **both** endpoints (source and destination). A
  deletion is checked at the deleted path. A copy is checked at the
  destination only (the source is read, not changed).
- A manifest change is detected at both rename endpoints.
- Non-UTF-8 paths are rejected rather than lossily converted.

## `checks`

| field | required | meaning |
| --- | --- | --- |
| `required` | yes | Non-empty, unique, case-sensitive check ids. |

A required check without evidence is `EVIDENCE_MISSING`. A check with status
`fail`, `error` or `skipped` is `ACCEPTANCE_FAILED`; only `pass` satisfies a
required check.

## `convergence`

| field | required | default | meaning |
| --- | --- | --- | --- |
| `require_approval` | no | `false` | Require an approval for the exact HEAD and contract. |

## `approval`

| field | required | default | meaning |
| --- | --- | --- | --- |
| `required` | no | `false` | Require an approval even without budget/manifest exceptions. |

## `freeze`

Optional release-freeze policy. It is consulted by `check`/`converge`; when
absent the freeze is disabled.

| field | required | default | meaning |
| --- | --- | --- | --- |
| `enabled` | no | `false` | Whether the freeze is active. |
| `since` | no | `null` | Revision the freeze started at. Without it, the whole `base..head` change is treated as post-freeze. |
| `allowed_paths` | no | `[]` | Path exceptions permitted during the freeze. Empty means nothing may change. |
| `forbidden_paths` | no | `[]` | Paths that may never change during the freeze (wins over `allowed_paths`). |

`--freeze-since REV` enables the freeze for one run even when the contract does
not, and overrides `since`.

## `follow_ups`

| field | required | default | meaning |
| --- | --- | --- | --- |
| `allowed_targets` | no | `[]` | Issue targets a follow-up transfer may reference. Empty accepts any non-empty target. |

Follow-up transfers and residual risks themselves are supplied at runtime
(`--convergence-record`, see [convergence.md](convergence.md)); the contract
only declares which targets are acceptable.

## Contract digest

The digest is `sha256:<hex>` over the **raw contract bytes**. Any edit,
including formatting or a comment, changes it. Evidence and approval records
pin this digest, so evidence produced under a weakened contract cannot be
reused against a trusted one.

Print it with:

```sh
quality-scope --contract quality-scope.toml contract digest
```

## Validation summary

- `schema_version` must be `1`.
- `issue.id` non-empty.
- At least one allowed path.
- All path patterns valid (see above).
- At least one dependency manifest.
- At least one required check; ids unique and non-empty.
- Budget fields must be present (they may be `0`).

Forbidden paths may overlap allowed paths; that is not a contradiction, because
forbidden always wins.
