# Capataz PROGRESS — クロスハーネス観測・自己改善コントロール層

いまの状態: 2026-12-24 リポジトリと土台を作成。CLI（`capataz status`）とデスクトップアプリで、Claude Code と Codex のログの保存先と件数を表示できる。セッションの監視は未実装。

## 関連ドキュメント

- 要件定義書: [`REQUIREMENTS.md`](REQUIREMENTS.md)
- Capataz 画面モック（v0.1 / 監視画面・設定画面）: [`mock/index.html`](mock/index.html)
- 企画・コンセプト・A+C 構成図: [`README.md`](README.md)
- 技術スタック方針: [`TECH-STACK.md`](TECH-STACK.md)
- 初期3案の比較図（HTML）: [`abc-diagram.html`](abc-diagram.html)

## 決定済みの事項

- 対象範囲: **A. Agent Watch / B. Evidence Gate / C. Retrospective → Hook** の3本柱すべてを要件に含め、**A（v0.1）→ B（v0.2）→ C（v0.3）** の順で段階リリースする（最初は A 単体でリリース可能にする）
- 基本原則: ベンダーのハーネスを書き換えない／既存の `AGENTS.md`・CI を奪わない／OS・絶対パス非依存／ローカルファースト・OSS
- 技術スタック: **Rust コア ＋ Tauri v2（Web UI）**（同じ Rust ワークスペースから CLI も配布）
- 対象 OS: **macOS / Linux**（`curl -fsSL ... | sh` 配布 ＋ デスクトップアプリ配布）

## 実装前に固めること（フェーズ別チェックリスト）

### 1. 要件（次のステップ）
- [x] プロダクト名・バイナリ名の決定（Capataz / `capataz`）
- [ ] OSS ライセンスの決定
- [ ] 対象ユーザーと最初のユースケース（個人ヘビーユーザー／複数プロジェクト並列運用）の確定
- [ ] 最初に対応するハーネスとログ取得範囲（例: Claude Code + Codex を先行、Antigravity は後続か同時か）
- [ ] **A. Agent Watch** の MVP 要件
  - [ ] 監視対象イベント（無進捗、残留プロセス、worktree 衝突、中断・サイレント停止）
  - [ ] しきい値（何分で無進捗とみなすか、誤検知をどう抑えるか）
  - [ ] 通知方法（OS 通知 / トレイバッジ / CLI 出力）
- [ ] **C. Retrospective → Hook** の MVP 要件
  - [ ] 集計期間・重複除去ルール（fork 会話など）
  - [ ] 抽出する繰り返しパターンと仕分け基準（フック化 / Agent Watch ルール化 / 記録のみ）
  - [ ] フック生成時の安全性（勝手に設定を書き換えず、差分プレビュー・明示適用・取り消し可能にする）
- [ ] 非機能要件・プライバシー要件
  - [ ] ログ内の秘密情報・実ユーザーデータの扱い（ローカル完結・外部送信なし・レポート出力時のマスク）
  - [ ] 常駐時の CPU / メモリ目標
  - [ ] 受け入れ条件（MVP 完了の判定基準）

### 2. 画面
- [ ] 画面遷移とウィンドウ構成の決定（メニューバーポップオーバー vs 詳細ウィンドウ）
- [ ] **A. Agent Watch** 画面ワイヤーフレーム（スレッド一覧、警告詳細、ログ抜粋、対象 worktree / PID 表示、ワンクリック導線）
- [ ] **C. Retrospective → Hook** 画面ワイヤーフレーム（期間サマリー、頻出パターン一覧、該当発言の根拠表示、フック提案の差分プレビュー・適用/無効化）
- [ ] 設定画面（監視対象ハーネス/ディレクトリ、通知ルール、しきい値、フック適用履歴）
- [ ] トレイアイコンの状態表現（正常 / 警告 / 衝突 / 停止中）とライト・ダーク対応
- [ ] 空状態・エラー状態・初回オンボーディング（ログ検出・権限案内）

### 3. 設計
- [ ] 実行モデル決定（Tauri アプリ内蔵 vs バックグラウンド常駐デーモンを CLI と共有）
- [x] フロントエンドのフレームワーク選定（React）
- [ ] 正規化イベントスキーマ（Claude Code / Codex / Antigravity 共通の JSONL 表現）
- [ ] SQLite スキーマ（`sessions`, `events`, `alerts`, `retro_runs`, `hook_proposals`, `settings` 等）
- [ ] 検知ロジック設計（A: 無進捗判定、PID 生存/親子追跡、worktree 衝突判定）
- [ ] 集計・フック生成設計（C: 重複除去キー、パターンルール定義、テンプレート差し込み方式）
- [ ] CLI コマンド設計（`watch` / `retro` / `hooks` / `status` など）と Tauri IPC コマンド一覧
- [ ] インストール・配布設計（`install.sh`、GitHub Releases ターゲット、macOS 署名/公証、Linux パッケージ依存）
- [ ] テスト設計（匿名化 fixture JSONL、OS 差分、CI マトリクス）

### 4. 実装着手準備
- [x] リポジトリの作成とワークスペースのリポジトリ一覧への登録
- [x] 設計（[`DESIGN.md`](DESIGN.md)）
- [x] 初期スキャフォールド（Cargo workspace + Tauri v2）
- [ ] CI（Linux / macOS）

## 履歴

- 2026-12-20: 自分の開発での実運用をもとに企画を整理。A + C 統合方針と Rust コア + Tauri v2 方針を決定し、`README.md`・`TECH-STACK.md`・`abc-diagram.html`・`PROGRESS.md` を作成。
- 2026-12-24: アプリ名を Capataz に決定。リポジトリを作成し、企画文書とモックをワークスペースの `tasks/harness-control-layer/concept/` から移した。

## 残作業・未決メモ

- 「1. 要件」の残り（対象ハーネス、A/C の MVP 境界、しきい値）を固めながら、v0.1 のセッション監視を実装する。
