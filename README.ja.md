# ShoHerd

[English](README.md) | 日本語

![ShoHerd のセッション一覧。状態、経過時間、衝突の警告が並ぶ](docs/images/hero.png)

Claude Code、Codex、Antigravity、Grok などの AI エージェントのセッション、容量、エージェントメモリ、会話履歴を手元で管理するアプリです。名前は「群れ」を意味する英語の herd から付けました。

対象は macOS と Linux です。監視では各ツールのデータを読むだけで、書き換えず、会話の内容を外部に送信しません。外に問い合わせるのは2つだけです。通信の相手の名前を調べるときに、IP アドレスと相手の候補の名前を DNS に問い合わせます。ShoHerd の新しい版があるかは GitHub に問い合わせます（設定でオフにできます）。効果音やアイコンの作成を頼んだときだけ、入力した説明文（アイコンを直すときは今の案も）を、選んだ Claude Code、Codex、Antigravity の CLI に渡します。

## 今できること

v0.1 を開発中で、まだ配布していません。macOS のアプリと CLI で次のことができます。

- **セッション:** 実行中のセッションと最近動いたセッション（最初は24時間以内。設定で変えられます）を、状態、作業の概要、CPU とメモリの使用量と一緒に並べます。応答なし、プロセスの残留、中断、同じ作業ツリーの同時変更を見つけると通知します。行から元のツールを開き、プロセスを終了できます。ターミナルで終えた CLI のセッションは、続きから開きます。
- **コンテキスト・ネットワーク:** セッションの行を開くと、エージェントに今送られている内容と、外との通信（相手、内容、送受信の量、時間）を確かめられます。通信はログファイルに書き出せます。通信の量は macOS だけで、ShoHerd が動いている間に限って測ります。
- **ストレージ:** エージェントが作ったフォルダと、各ツールのデータの容量を表示します。
- **エージェントメモリ・会話履歴:** ディレクトリごとに容量を集計します。
- **片付け:** エージェントが作ったフォルダ（`node_modules`、`target`、作業ツリーなど）、エージェントメモリ、会話履歴を OS のゴミ箱に移せます。完全な削除はしません。
- **常駐:** 画面を閉じてもメニューバー（Linux はトレイ）に残り、監視を続けます。
- **アップデート:** 新しい版が出ると知らせます。「更新して再起動」を押すまで入れ替えません。
- **`shoherd watch`:** 同じ監視の結果をターミナルに表示します。

本物のゴミ箱への移動とプロセスの終了は、開発中の決まりで実行していないため、動作を確認していません。Linux は自動テストだけで、実機では確認していません。

保存先は `~/.claude/projects` と `~/.codex/sessions` です。`CLAUDE_CONFIG_DIR` と `CODEX_HOME` を設定している場合は、そちらを使います。

## 開発

Rust（`Cargo.toml` の `rust-version` 以上）、Node.js、pnpm が必要です。Linux では [Tauri の前提パッケージ](https://v2.tauri.app/start/prerequisites/#linux)も入れてください。

```sh
pnpm install
pnpm dev                                 # デスクトップアプリを起動
cargo run --bin shoherd -- status        # CLI で保存先を確認（--json で JSON 出力）
cargo run --bin shoherd -- watch --once  # 監視の結果を1回だけ表示
pnpm check                               # lint、型検査、整形、clippy、テスト、E2E
pnpm lint                                # 画面のコードだけを検査（oxfmt、oxlint、fallow）
pnpm format                              # 画面のコードを oxfmt で整形
pnpm specs                               # 状態の移り変わりを TLA+ で検査（Java が必要）
pnpm deny                                # Rust の依存の脆弱性とライセンスを検査（cargo-deny）
pnpm --filter desktop libraries          # 依存を変えた後に、アプリに出すライブラリのライセンス一覧を作り直す
pnpm app                                 # 手元で確かめる .app を数秒で作り、入れ替えて起動（macOS）
pnpm build --bundles app                 # 配布用と同じ macOS の .app を作る
```

開発中は `pnpm dev` を起動したままにします。画面の変更は保存するとすぐに反映され、Rust の変更は数秒でビルドし直して再起動します。セッションと設定は本物のデータを使い、アプリを終了すると `pnpm dev` も止まります。ShoHerd は同時に1つしか動かないので、`.app` 版は先に終了してください。

通知やログイン時の自動起動など、`.app` でしか確かめられないものは `pnpm app` で確かめます。プッシュの前に `pnpm check` を通します。

`pnpm check` の E2E には Google Chrome と WebKit を使います。初回だけ `pnpm --filter desktop exec playwright install webkit` を実行してください。

## 構成

| 場所 | 役割 |
|---|---|
| `crates/shoherd-core` | 型、状態の判定、伏せ字 |
| `crates/shoherd-adapters` | 各ツールのローカルデータの読み取り |
| `crates/shoherd-service` | 定期監視、設定の保存、開く・終了・ゴミ箱の操作 |
| `crates/shoherd-cli` | `shoherd` コマンド |
| `crates/shoherd-e2e` | テスト用の匿名データと、画面をつなぐサーバー |
| `apps/desktop` | デスクトップアプリ（Tauri v2 + React） |
| `locales` | 9言語の文。画面と通知で共有する |
| `specs` | 通知、メニューバーの印と動き、手動の並び順、終了、ゴミ箱、Codex の対応付け、閉じた画面の片付けの TLA+ 仕様 |
| `.agents/skills` | このリポジトリで作業する AI エージェント向けの手順（`.claude` は `.agents` へのリンク） |
| `docs` | [企画](docs/README.md)、[要件](docs/REQUIREMENTS.md)、[アーキテクチャの図解](docs/ARCHITECTURE.md)、[設計](docs/DESIGN.md)、[技術構成](docs/TECH-STACK.md)、[配布の計画](docs/RELEASE.md)、[進捗](docs/PROGRESS.md)、[画面のモック](docs/mock/index.html) |

実データで動作を確かめるときは、`SHOHERD_READ_ONLY=1` を付けて実行ファイルを直接起動します。ゴミ箱への移動とプロセスの終了ができなくなります。

アイコンを変えるときは `apps/desktop/app-icon.svg` を編集し、`pnpm --filter desktop tauri icon app-icon.svg` で `src-tauri/icons` の画像を作り直します。

## ライセンス

[MIT](LICENSE) です。ShoHerd は非公式のプロジェクトで、Anthropic、OpenAI、Google、T3 Tools、cmux、Herdr、Orca とは提携しておらず、承認も受けていません。製品名は各社のものです。各社のロゴはこのリポジトリに含めず、macOS では PC に入っているアプリのアイコンを表示します。
