# ShoHerd — クロスハーネス観測・自己改善コントロール層

作成日: 2026-12-20
状態: はじめの企画の記録。このうち作るのは A だけで、B と C は 2026-12-31 に計画から外した。今の計画は [`PROGRESS.md`](PROGRESS.md) と [`REQUIREMENTS.md`](REQUIREMENTS.md) にある。

## 目的とポジショニング

Codex、Claude Code、Antigravity などのベンダー製 CLI / ハーネスをそのまま使い、**その上にオープンな観測・自己改善層を外付けする**開発者向けプロダクト。

T3 Code / Orca / Herdr / Vibe Kanban など「並列で動かす・隔離する・通知する」層はすでに混雑しているため、本プロダクトは **「今動いているエージェントを見守る（A）」ことと、「過去のログから再発パターンを拾ってフックで二度と起こさない（C）」ことを1つのループに統合する**。

### 既存プロダクトとの違い

- **並列ランナー系（T3 Code / Orca / Vibe Kanban 等）**: 起動・worktree 隔離・画面/通知の制御が中心。本プロダクトはそこを置き換えず、横からセッションログ・プロセス・Git worktree を読む。
- **重厚な形式検証系（Invar 等）**: macOS 専用・絶対パス依存・既存フローの二重管理になりやすい。本プロダクトは **OS 非依存・絶対パス非依存・既存の `AGENTS.md` や CI を奪わない外付け設計** にする。
- **入れた初日から効く**: C のログ集計は既存の JSONL を読むだけでその場から価値が出て、A の Agent Watch は今動いているセッションにすぐ効く。

---

## 製品の2本柱（A + C の統合）

### A. Agent Watch（実行中：観測・暴走検知・自動進捗報告）

解決する痛み:
- 「今何してる？」「あとどれぐらい？」を何度も人間が聞きに行く負担。
- キャンセル失敗したローカル実行の放置、中断後のサイレント停止（`<synthetic>` な `No response requested.` など）、同一チェックアウトを別スレッドが取り合う事故。

やること:
- Claude Code / Codex / Antigravity 等のセッションログ（JSONL）と子プロセス・Git worktree を横から監視する。
- 一定時間ツール/出力が進まない場合、またはキャンセル後にプロセスが残留している場合に検知して自動報告・通知する。
- 同一ワークツリー／ブランチへの複数スレッドの同時変更や未整理の切り替えを警告する。
- ターン中断で止まった場合や、長時間ターンで人間への途中共有が途絶えた場合を検出する。

### C. Retrospective → Hook（実行後：振り返りの自動化と強制化）

解決する痛み:
- `AGENTS.md` やルールに書いても守られない問題（`compact` 後の英語化、PR 本文の文字化け、未コミット放置、設計方針のずれ、食い違いの繰り返し指摘）。
- 手動での振り返りに手間がかかり、せっかく見つけた再発パターンがプロンプト追記で終わる。

やること:
- 複数ハーネスのセッションログ（JSONL）を重複除去して横断集計する。
- 状態確認の回数、繰り返された指摘、方針ずれによる手戻り（PR close ややり直し）、中断・サイレント停止を定量化する。
- 「文書に追記しても効かないもの」を分類し、**フック（`PreToolUse` / `PostToolUse` / `Stop` / `SessionStart`）や CI チェックのひな形**へ昇格させる。
- 生成したフックの監視ルールはそのまま **A. Agent Watch** の検知条件・通知ルールにも反映される。

### （スコープ外 / 将来候補）B. Evidence Gate

初期製品からは外す。理由は、B（チェックリスト一致率・PR 単位の SHA-256 証拠束縛）は対象チームの PR 運用・チェックリスト形式・CI との結合が重く、A + C だけの「データ源が完全に揃う（JSONL + Hooks + OS プロセス + worktree）」軽さと初日からの導入しやすさを損なうため。将来、別プラグインまたは上位機能として検討する。

---

## 基本原則（設計の制約）

1. **ハーネスを書き換えない**: ベンダーの CLI / SDK はそのまま起動し、セッションログ・フック・プロセス・Git 情報から必要なデータだけ取る。
2. **既存ワークフローを奪わない**: 独自の仕様 DSL や 5 段階ゲートの全面必須化はしない。既存の `AGENTS.md`・チェックリスト・CI に外付けできる。
3. **OS・環境非依存**: Linux（GitHub Actions 等）でも macOS でも動き、個人環境の絶対パスや OS 固有バイナリハッシュをリポジトリ設定に含めない。
4. **改ざん不能な検証側**: 検証ルール・受け入れ条件の基準版・証拠レシートは、実装エージェントが勝手に書き換えられない領域/ハッシュで検証する。
5. **オープンコア / ローカルファースト**: データはローカル（または自前サーバー）に残し、コアとアダプター（ログパーサー、フックひな形）は OSS として拡張可能にする。

---

## 想定アーキテクチャと A + C 製品イメージ

- 要件定義書: [`REQUIREMENTS.md`](REQUIREMENTS.md)
- 技術スタック方針: [`TECH-STACK.md`](TECH-STACK.md)（**Rust コア ＋ Tauri v2（Web UI）**、macOS / Linux、OSS、`curl | sh` 配布）
- 配布の計画: [`RELEASE.md`](RELEASE.md)（署名、公証、自動アップデート）
- ビジュアル版（初期3案の比較 HTML）: [`abc-diagram.html`](abc-diagram.html)

### 共通基盤とデータの流れ（A + C 統合ループ）

```mermaid
flowchart LR
    subgraph H["ベンダー製ハーネス（無改造）"]
        CC["Claude Code"]
        CX["Codex"]
        AG["Antigravity"]
    end

    subgraph S["横から読むセンサー（OS/絶対パス非依存）"]
        J["JSONL セッションログ"]
        HK["Hooks イベント"]
        PS["OS プロセス"]
        WT["Git worktree"]
    end

    subgraph DB["ローカル台帳（SQLite）"]
        EV["正規化イベント / 発生履歴 / フック状態"]
    end

    A["A. Agent Watch（今・実行中）"]
    C["C. Retrospective → Hook（過去・実行後）"]

    H --> S --> DB
    DB --> A
    DB --> C
    C -. "生成したフック・検知ルールを反映" .-> A
    A -. "検知イベントをログとして蓄積" .-> DB
```

### A. Agent Watch（実行中：`shoherd watch --all-threads`）

画面イメージ（稼働中の全スレッドを一覧し、異常だけ色分けして出す）:

| スレッド | 表示する状態 | 判定バッジ |
| --- | --- | --- |
| `claude · pr-128` | テスト実行中（12/18件）・最終出力 28秒前・`wt/auth-guard` | `正常進行` |
| `codex · eval-run` | ツール呼び出し後 11分間無進捗（キャンセル要求後の残留 PID 48210 を検知） | `要確認 / 残留` |
| `claude · sidechat` | `repo/ei` がメインスレッドと同一チェックアウトで衝突（別ブランチ編集中） | `衝突警告` |

### C. Retrospective → Hook（実行後：`shoherd retro --since 7d --propose-hooks`）

```mermaid
flowchart LR
    subgraph P1["① 頻出パターン抽出（JSONL 重複除去）"]
        I1["状態確認「今何してる？」: 55回"]
        I2["食い違いの繰り返し報告: 17回"]
        I3["実装後の設計方針ずれ: 13回"]
        I4["PR 文字化け / 英語化: 5回"]
    end

    subgraph P2["② 対策レベルの仕分け"]
        T1["プロンプト追記では再発 → フック強制"]
        T2["無進捗・衝突 → Agent Watch 検知ルール"]
        T3["ハーネス中断バグ → 記録・検知のみ"]
    end

    subgraph P3["③ 自動生成する強制策"]
        H1["PostToolUse: 10分無報告で進捗通知"]
        H2["Stop / compact: 日本語回答チェック"]
        H3["Pre-PR CI: 文字化け検査"]
    end

    P1 --> P2 --> P3
```

### 循環ループ

`A. 実行中に異常・無進捗を見つけて守る` → `ログが貯まる` → `C. 繰り返しパターンを抽出しフック/検知ルールを生成する` → `次の A が賢くなる`

---

## 進め方（段階的 MVP 案）

A と C は **1つの共通アダプター（JSONL ログ＋Git/プロセス参照）** を共有できるため、以下の3段階で出す。

1. **Phase 0（共通土台）**: Claude Code / Codex / Antigravity のセッションログ正規化アダプターとローカル SQLite ストアを最小 CLI で作る。
2. **Phase 1（C: Retro → Hook）**: 既存の過去 JSONL ログを読むだけでその場から価値が出る。期間指定の重複除去・頻出パターン抽出・フックひな形生成を最初に完成させる。
3. **Phase 2（A: Agent Watch）**: 同じ SQLite 台帳とアダプターの上に、リアルタイム監視（無進捗・残留プロセス・worktree 衝突・中断死）と進捗サマリー出力を載せる。

※ B（Evidence Gate）は将来プラグイン／上位機能として残す。

---

## 根拠とした既存運用・知見

- 週次振り返り（Claude Code ログ集計）や長時間作業・フック・評価運用の実体験
- 自分の開発での検証・ゲート運用:
  - `.agents/skills/refining-game-prototypes/SKILL.md`
  - `.agents/skills/auditing-game-screen-readability/SKILL.md`
  - `.agents/skills/indie-game-launch/SKILL.md`

---

## 未決事項・次に決めること

- 実装言語と配布形態（例: TypeScript / Node CLI vs Rust 単一バイナリ）
- 最初の対象ハーネス（Claude Code + Codex を優先し、Antigravity をどこで入れるか）
- T3 Code / 外部フックとの連携境界（通知先、CLI 出力、軽量ローカル Web UI の要否）
