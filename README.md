# Capataz

Claude Code や Codex などの AI エージェントのセッション、容量、会話メモリ、会話履歴を手元で管理するアプリです。名前はスペイン語で「現場監督」を意味し、「カパタス」と読みます。

対象は macOS と Linux です。各ツールのデータは読み取り専用で扱い、外部に送信しません。

## 今できること

開発の初期段階です。Claude Code と Codex の会話ログの保存先を検出し、ファイル数を表示します。セッションの監視、ストレージ、会話メモリ、会話履歴の画面はまだありません。

保存先は `~/.claude/projects` と `~/.codex/sessions` です。`CLAUDE_CONFIG_DIR` と `CODEX_HOME` を設定している場合は、そちらを使います。

## 開発

Rust（`Cargo.toml` の `rust-version` 以上）、Node.js、pnpm が必要です。Linux では [Tauri の前提パッケージ](https://v2.tauri.app/start/prerequisites/#linux)も入れてください。

```sh
pnpm install
pnpm dev                      # デスクトップアプリを起動
cargo run -- status           # CLI で保存先を確認（--json で JSON 出力）
pnpm check                    # 型検査、整形、clippy、テスト
pnpm build --bundles app      # macOS の .app を作る
```

## 構成

| 場所 | 役割 |
|---|---|
| `crates/capataz-core` | CLI とアプリで共有する型 |
| `crates/capataz-adapters` | 各ツールのローカルデータの読み取り |
| `crates/capataz-cli` | `capataz` コマンド |
| `apps/desktop` | デスクトップアプリ（Tauri v2 + React） |
| `docs` | [企画](docs/README.md)、[要件](docs/REQUIREMENTS.md)、[アーキテクチャの図解](docs/ARCHITECTURE.md)、[設計](docs/DESIGN.md)、[技術構成](docs/TECH-STACK.md)、[進捗](docs/PROGRESS.md)、[画面のモック](docs/mock/index.html) |

アイコンを変えるときは `apps/desktop/app-icon.svg` を編集し、`pnpm tauri icon` で `src-tauri/icons` の画像を作り直します。
