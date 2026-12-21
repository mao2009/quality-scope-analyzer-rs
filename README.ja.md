# quality-scope

AI支援開発のための、決定論的な開発範囲・変更予算・収束判定チェッカー。

`quality-scope` はコードがAI生成かどうかを推測しない。バージョン管理された
明示的な開発契約と、観測可能なGit差分、機械可読な検証証跡を照合し、一致しない
箇所を報告する。目的は主観的な品質の最大化ではなく、宣言した範囲に対する
「適正品質」への収束である。

安全性、データ整合性、セキュリティ、必須検証を「過剰品質」として除外することは
ない。

## できること

- 契約に基づく範囲検証: 許可/禁止パス、renameの両端点、削除、依存manifest変更。
- 変更予算: ファイル数、追加行数、削除行数。超過は承認要求であり、自動的な
  品質判定ではない。
- 収束判定: 証跡は完全HEADと契約digestに固定され、必須チェックがすべて
  passであること。承認は別HEADへ継承されない。
- 安定したRule ID、バージョン管理されたJSON出力、文書化されたExit code。

## できないこと

- AI生成コードの識別、LLMによる主観評価。
- 汎用AST解析、自動コード修正。
- AIエージェントの起動・停止。
- 承認者や証跡作成者の認証。整合性のみを検証する。
  [docs/trust-boundary.md](docs/trust-boundary.md) を参照。

## 動作環境

- Rust 1.88以上（MSRV）
- Git 2.24以上
- Linux / Windows / macOS

## ビルド

```sh
cargo build --release
# 実行ファイル: target/release/quality-scope
```

## クイックスタート

`quality-scope.toml`:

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

2つのコミットを比較:

```sh
quality-scope --contract quality-scope.toml check \
  --base "$(git rev-parse origin/main)" \
  --head "$(git rev-parse HEAD)"
```

作業ツリーは変更しない。読み取り専用のGitコマンドのみを使用する。

## コマンド

| コマンド | 用途 |
| --- | --- |
| `check --base REV --head REV [--freeze-since REV]` | 範囲、禁止パス、manifest、予算、凍結範囲の検証。 |
| `converge --base REV --head REV --evidence FILE [--approval FILE] [--previous-report FILE]... [--convergence-record FILE] [--final-review-head REV] [--freeze-since REV]` | 受入条件、ラウンド履歴、マージ可否の判定。 |
| `contract validate` | 契約のパースと検証。 |
| `contract digest` | 契約ファイル生バイト列のSHA-256 digestを表示。 |
| `approve --head REV --approved-by NAME` | **未認証**の承認レコードを出力。 |

共通オプション: `--contract PATH`, `--repo PATH`, `--format human|json`。

## Exit code

| Exit | 状態 |
| --- | --- |
| 0 | `PASS`, `CONVERGENCE_ELIGIBLE` |
| 1 | `SCOPE_VIOLATION`, `EVIDENCE_MISSING`, `EVIDENCE_STALE`, `ACCEPTANCE_FAILED` |
| 2 | `INVALID_INPUT` |
| 3 | `APPROVAL_REQUIRED`, `APPROVAL_STALE` |

証跡の欠落・古さをPASSとして扱うことはない。

## 検証証跡と収束判定

```json
{
  "schema_version": 1,
  "head_sha": "<完全なコミットID>",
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

必須チェックを満たすのは `"status": "pass"` のみ。`fail`、`error`、
`skipped` は受入失敗として扱う。

### 収束ラウンド・後続移管・リリース凍結

`--previous-report`（繰り返し指定、古い順）で過去の機械可読レポートを渡すと、
ラウンド数、解消・再発・新規・重複の指摘、重大度の推移を算出する。指摘の同一性は
安定フィールド（Rule ID、対象、証跡/チェックID）のみで決まり、メッセージ文面は
使わない。`--convergence-record` は後続移管とOwner承認済み残余リスクを渡し、
`--final-review-head` は `MERGE_READY` 前に現在のHEADと一致する必要がある。
契約の `[freeze]` セクション（または `--freeze-since`）はリリース凍結中の
範囲外変更を拒否する。詳細は [docs/convergence.md](docs/convergence.md)。

## 信頼境界

このCLIは整合性チェッカーであり、強制点ではない。候補ブランチは自身の契約・
証跡・承認を書き換え得る。CI側で保護されたbase commitの契約、信頼できる
ワークフローの証跡、保護された環境または外部システムの承認を使用する必要が
ある。詳細は [docs/trust-boundary.md](docs/trust-boundary.md) と
[docs/ci-integration.md](docs/ci-integration.md)。

## ワークスペース構成

| Crate | 責務 |
| --- | --- |
| `quality-scope-contract` | 契約モデル、TOMLローダー、検証、digest、パス照合。 |
| `quality-scope-adapter-git` | 読み取り専用Git差分アダプタ（NUL区切り解析）。 |
| `quality-scope-analyzer` | 範囲・予算・受入・収束の決定論的エンジンとレポート。 |
| `quality-scope-cli` | `quality-scope` CLI、出力形式、Exit code。 |

## 開発

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# MSRV（ツールチェーンがある場合）
cargo +1.88 check --workspace --locked
```

## ドキュメント

- [契約リファレンス](docs/contract-reference.md)
- [収束・後続移管・凍結](docs/convergence.md)
- [Rule IDと状態](docs/rule-ids.md)
- [信頼境界](docs/trust-boundary.md)
- [CI連携](docs/ci-integration.md)
- [制約事項](docs/limitations.md)
- [JSON Schema](schemas/)

## ライセンス

MIT。[LICENSE](LICENSE) を参照。
