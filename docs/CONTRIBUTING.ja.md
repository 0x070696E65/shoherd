# ShoHerd の開発に参加する

[English](../CONTRIBUTING.md) | 日本語

## 準備

Rust（`Cargo.toml` の `rust-version` 以上）、Node.js、pnpm と、OS ごとの [Tauri の前提パッケージ](https://v2.tauri.app/start/prerequisites/)が必要です。

```sh
pnpm install
pnpm --filter desktop exec playwright install webkit    # E2E に使う。初回だけ
pnpm dev
```

開発中は `pnpm dev` を起動したままにします。画面の変更は保存するとすぐに反映され、Rust の変更は数秒でビルドし直して再起動します。アプリを終了すると `pnpm dev` も止まります。ShoHerd は同時に1つしか動かないので、`.app` 版は先に終了してください。

`pnpm dev` は、本物のセッションと設定を使います。ゴミ箱への移動とプロセスの終了が起きないようにするには、`SHOHERD_READ_ONLY=1 pnpm dev` で起動します。Finder から開いたアプリには、この変数は渡りません。

## 変更を確かめる

プッシュの前に `pnpm check` を通します。E2E には WebKit と Google Chrome を使います。

| コマンド | 内容 |
|---|---|
| `pnpm check` | lint、型検査、整形、clippy、テスト、E2E |
| `pnpm lint` | 画面のコードだけを検査（oxfmt、oxlint、fallow） |
| `pnpm format` | 画面のコードを oxfmt で整形 |
| `pnpm specs` | 状態の移り変わりを TLA+ で検査（Java が必要） |
| `pnpm deny` | Rust の依存の脆弱性とライセンスを検査（cargo-deny） |
| `pnpm --filter desktop libraries` | アプリに出すライブラリのライセンス一覧を作り直す。依存を変えた後に実行する |
| `pnpm app` | 手元で確かめる `.app` をすばやく作り、入れ替えて起動（macOS）。通知やログイン時の自動起動を確かめるときに使う |
| `pnpm build --bundles app` | 配布用と同じ `.app` を作る（macOS） |

コマンドを入れずに試すときは、`cargo run --bin shoherd -- watch --once` を実行します。

本物の会話ログ、会話の文、秘密の値、個人のパスを、コード、テスト、スクリーンショットに入れないでください。E2E は `crates/shoherd-e2e` の作りもののデータで動きます。テストで本物のファイルをゴミ箱に移したり、本物のプロセスを終了したりしてはいけません。

動作を変えたら、文書も直します。`README.md` にはアプリと同じ9言語の版（`docs/readme/README.<言語>.md`）が、`CONTRIBUTING.md` には日本語版（`docs/CONTRIBUTING.ja.md`）があります。どの版も同じ内容に揃えます。README の先頭のバッジとリンクは、全言語で共通です。

## 構成

| 場所 | 役割 |
|---|---|
| `crates/shoherd-core` | 型、状態の判定、伏せ字 |
| `crates/shoherd-adapters` | 各ツールのローカルデータの読み取り |
| `crates/shoherd-service` | 定期監視、設定の保存、更新、開く・終了・ゴミ箱の操作 |
| `crates/shoherd-cli` | `shoherd` コマンド |
| `crates/shoherd-e2e` | テスト用の作りもののデータと、画面をつなぐサーバー |
| `apps/desktop` | デスクトップアプリ（Tauri v2 + React） |
| `apps/lp` | [公式サイト](https://shoherd.pages.dev/ja/)（[使い方](../apps/lp/README.md)） |
| `locales` | 9言語の文。画面と通知で共有する |
| `specs` | 通知、更新、ゴミ箱への移動など、状態の移り変わりの TLA+ 仕様 |
| `.agents/skills` | このリポジトリで作業する AI エージェント向けの手順（`.claude` は `.agents` へのリンク） |
| `docs` | 設計の文書 |

`docs` には、[企画](README.md)、[要件](REQUIREMENTS.md)、[アーキテクチャの図解](ARCHITECTURE.md)、[設計](DESIGN.md)、[技術構成](TECH-STACK.md)、[配布の計画](RELEASE.md)、[進捗](PROGRESS.md)、[画面のモック](mock/index.html)があります。

アプリのアイコンを変えるときは `apps/desktop/app-icon.svg` を編集し、`pnpm --filter desktop tauri icon app-icon.svg` で `src-tauri/icons` の画像を、`pnpm --filter desktop icons:logo` で `logos` のロゴを作り直します。
