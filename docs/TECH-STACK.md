# 技術スタック方針（Rust コア ＋ Tauri v2）

作成日: 2026-12-20
状態: 方針決定（依存バージョンは `Cargo.toml` / `package.json` とロックファイルを参照する）

## 採用方針

- **コア・常駐監視・ログ集計・CLI**: **Rust**（単一バイナリ化可能な Cargo ワークスペース）
- **デスクトップ殻・メニューバー/トレイ常駐**: **Tauri v2**
- **可視化画面（UI）**: **Web フロントエンド**（TypeScript + React + Vite）
- **対象 OS**: **macOS / Linux**（Windows は初期対象外）
- **ライセンス / 形態**: オープンソース（MIT）、ローカルファースト

---

## 選定理由（比較）

| 方式 | 判断 | 理由 |
| --- | --- | --- |
| **Rust コア ＋ Tauri v2（採用）** | ◎ | 常駐ツール（A. Agent Watch）に必須の低メモリ・軽量性を確保しつつ、振り返りレポート（C. Retro → Hook）のチャート・テーブル・日本語描画・選択コピーを Web 技術で高速に作れる。同じ Rust コアから CLI も配布できる |
| Electron | ×（見送り） | 複数の重い CLI エージェントを並列で動かす横で、常駐監視ツールが Chromium 分のメモリを消費するのは弱点になりやすい |
| 純 Rust GUI（`egui` / `iced` / `GPUI`） | ×（見送り） | 日本語フォント描画・折り返し・IME・文字選択コピーと、C の可視化ダッシュボード制作コストが重くなる |
| Rust 単一バイナリ + 埋め込み Web UI | △（補完案） | `curl \| sh` や SSH / ヘッドレス Linux とは相性が良い。将来、同一コアに `axum` + `rust-embed` の薄いサーバーモードを足す余地を残す |

※ 参考に確認した OSS 動向（2026-12-20 時点）:
- フル ADE 系（T3 Code / Orca）は Electron が多い。
- メニューバー/トレイ常駐モニター系（`github-copilot-usage-tauri`、`melsomino/ai-agent-monitor`、`ai-usagebar`）は Rust / Tauri v2 系が主流。
- `openhackai/openhack` は TypeScript（Bun）+ React/Vite のローカル Web ダッシュボード構成（Rust・Electron 不使用）。

---

## Cargo ワークスペース構成案

コアロジックを Tauri から完全に切り離し、**CLI と GUI が同じコアを参照する構造**にする。

```text
<repo-root>/
├── crates/
│   ├── shoherd-core/       # 正規化イベント型、SQLite 台帳、検知ルール（A）、集計・フック生成（C）
│   ├── shoherd-adapters/   # ハーネス層（Claude / Codex / Antigravity の CLI・純正アプリ）＋オーケストレーター層（T3 Code / Orca / Herdr 等）の read-only アダプター、OS プロセス、Git worktree 監視
│   └── shoherd-cli/        # CLI バイナリ（watch / retro / hooks / serve など。curl | sh の対象）
├── apps/
│   └── desktop/
│       ├── src-tauri/  # Tauri v2（トレイ常駐、ポップオーバー制御、shoherd-core 呼び出し、通知）
│       └── src/        # Web UI（A: 稼働一覧・警告 / C: 期間集計・フック提案）
├── install.sh          # macOS / Linux 向けインストーラー（curl -fsSL ... | sh）
└── scripts/            # 検査、配布用のビルド
```

---

## レイヤー別の技術候補

| レイヤー | 採用 / 候補 | 備考 |
| --- | --- | --- |
| 非同期ランタイム | `tokio` | ログ監視（ファイル tail）、タイマー、IPC、OS プロセス監視 |
| ローカル DB | SQLite（`rusqlite` または `sqlx`） | 単一ファイル。重複除去、期間集計、検知履歴、生成フック状態の永続化 |
| ファイル監視 | `notify` | セッションログ（JSONL）の追記検知。取りこぼし防止に低頻度ポーリング併用も検討 |
| シリアライズ | `serde` / `serde_json` | JSONL パース、Tauri IPC、フック JSON 生成 |
| 通信の量 | macOS の `nettop`（標準で入っている） | 接続ごとの送信と受信の量。管理者の権限が要らない。Linux は未対応 |
| OS プロセス監視 | `sysinfo` または OS 固有 API | キャンセル後の残留プロセス検知（PID / 起動時刻 / 親子関係） |
| Git worktree 調査 | `git` CLI 呼び出し または `gix` | 同一チェックアウト／別ブランチ衝突の検知 |
| CLI 引数 | `clap` | `shoherd watch` / `shoherd retro` / `shoherd hooks` など |
| トレイ・配置（Tauri） | `tauri`（`tray-icon`）+ `tauri-plugin-positioner` | メニューバー/トレイ直下へのポップオーバー表示、ドック非表示 |
| 通知 | `tauri-plugin-notification` | 無進捗・残留プロセス・worktree 衝突・中断死の OS 通知 |
| フロントエンド | TypeScript + Vite + React | チャート・テーブル・差分表示の生産性優先。初期は軽量な構成にする |
| Rust 側への問い合わせ | **TanStack Query** | 読み込み、取り直し、古い結果の破棄を任せ、`useEffect` で書かない |
| lint と整形（画面） | **oxlint**、**oxfmt**、**fallow** | `useEffect` の禁止、型を使う検査、使っていないコードと重複の検出。設定は `.oxlintrc.json`、`.oxfmtrc.json`、`.fallowrc.jsonc` |
| アイコン | **Lucide**（`lucide-react` 等） | 約 1,700 個の統一されたアウトライン SVG（ISC ライセンス）。Vite の tree-shaking が効きやすく、Tauri v2 の軽量バイナリと相性が良い。Material Symbols は Web フォント丸ごと同梱すると数 MB 肥大化するため見送り |

---

## 配布戦略（macOS / Linux）

### 1. CLI / コア（`curl -fsSL ... | sh`）
- GitHub Releases に `macos-arm64`、`linux-x64`、`linux-arm64` のビルド済みバイナリを配置する。
- `install.sh` が OS・アーキテクチャを判別してダウンロードし、チェックサムと公証を確かめて配置する。macOS ではアプリも入れる。
- 既存の `AGENTS.md` やユーザー設定を勝手に書き換えない。フック登録は明示コマンドで行う。

### 2. デスクトップアプリ（Tauri v2）
- **macOS**: `.dmg` / `.app`（Homebrew Cask 対応も視野）。
  - 配布時は Apple Developer 署名と Notarization（公証）が必要。手順と自動アップデートの計画は [`RELEASE.md`](RELEASE.md)。
  - メニューバーアイコンは `iconIsTemplate: true` でライト/ダーク自動追従。
  - 初期はドック非表示・装飾なしポップオーバーを基本にし、詳細画面（C の振り返り）は通常ウィンドウまたはタブ切替にする。
- **Linux**: AppImage / `.deb` / `.rpm` を対象に検討。
  - **WebKitGTK** と **StatusNotifierItem / AppIndicator（`libayatana-appindicator3`）** への依存が発生する。
  - GNOME 環境ではトレイ表示に拡張機能（AppIndicator Support 等）が必要なケースがある。CLI 単体でも同じ情報が見られる導線を維持する。

---

## テスト・検証方針

- `shoherd-core` と `shoherd-adapters`: 匿名化した実ログ形状の fixture JSONL を使い、重複除去・パターン抽出・異常検知・フック生成を Rust のユニットテストで検証する。
- 個人環境の絶対パスにテストや設定を依存させない。
- CI（GitHub Actions）は Linux（`ubuntu-latest`）と macOS（`macos-latest`）でビルド・テストが通る状態を保つ。
- 公式サイト（`apps/lp`）だけの変更では、アプリの CI を動かさず、`lp.yml` で静的チェック、ビルド、テストだけを Linux で行う。

---

## 次に決めること

- SQLite クレート（`rusqlite` の bundled か `sqlx` か）
- `shoherd-cli` とデスクトップアプリ（Tauri）のプロセス関係（アプリ内蔵か、バックグラウンド常駐デーモンを共有するか）
- 最初に対応するハーネスの優先順（Claude Code + Codex を先行し、Antigravity を次に追加する案）
