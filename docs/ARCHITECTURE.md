# ShoHerd のアーキテクチャ

v0.1 の仕組みを図で示す。判定の条件や例外の細かい決まりは[設計書](DESIGN.md)にある。

## 1. 全体の構成

ShoHerd は、エージェントが残すログと動いているプロセスを読むだけで、エージェントには何も組み込まない。例外は、利用者が設定の「MCP」で押したときに、ShoHerd を登録することだけとする。登録には、ツール自身のコマンドを使う。コマンドで書けない Antigravity のプロジェクトの設定だけは、OS に入っている道具で書き換える。判定はすべて Rust で行い、React は表示を受け持つ。会話の内容は外部に送らない。外部に問い合わせるのは、通信の相手の名前を調べる DNS と、新しい版を調べる GitHub だけとする。

```mermaid
flowchart TB
  subgraph SRC["読み取り元（読むだけ）"]
    direction LR
    CC["Claude Code<br/>~/.claude"]
    CX["Codex<br/>~/.codex"]
    T3["T3 Code<br/>~/.t3 の SQLite"]
    PS["動いている<br/>プロセス"]
    GIT["Git の<br/>作業ツリー"]
    NT["通信の量<br/>nettop（macOS）"]
  end

  SRC --> AD["shoherd-adapters<br/>形式ごとの読み取り"]
  AD --> SV["shoherd-service<br/>定期監視・設定・操作"]
  CORE["shoherd-core<br/>状態の判定・伏せ字"] <--> SV
  SV <--> CFG[("settings.json<br/>設定・監視対象外<br/>network/<br/>通信の記録")]

  SV --> OUT
  subgraph OUT["利用者が触るもの"]
    direction LR
    APP["デスクトップアプリ<br/>Tauri + React"]
    TRAY["トレイ・通知<br/>効果音"]
    CLI["shoherd コマンド<br/>status / watch / context"]
  end
```

| 部品 | 受け持ち | してはいけないこと |
|---|---|---|
| `shoherd-core` | 型、状態の判定、伏せ字、警告の抑制、通信と会話の記録の突き合わせ | ファイルやプロセスに触る |
| `shoherd-adapters` | ログ、プロセス、Git、T3 Code、cmux、容量、通信の量の読み取り | 書き込み、状態の判定 |
| `shoherd-service` | 2秒ごとの監視、設定と通信の記録の保存、ツールを開く・終了・ゴミ箱 | 画面の都合を持つ |
| `apps/desktop`（Rust 側） | 画面との受け渡し、トレイ、通知 | 判定 |
| `apps/desktop`（React 側） | 表示、絞り込み、並び替え | ファイルやプロセスに触る |
| `shoherd-cli` | ターミナルへの表示 | 削除、プロセスの終了、ログイン、設定の変更（監視から外すことと、色だけは変えられる） |

## 2. 監視の流れ

```mermaid
sequenceDiagram
  autonumber
  participant L as ログ・プロセス
  participant S as service（監視スレッド）
  participant C as core（判定）
  participant R as React
  participant O as OS の通知

  loop 表示中は2秒、非表示中は5秒ごと
    S->>L: 変わったファイルの続きだけを読む
    L-->>S: 新しい行、プロセスの一覧
    S->>C: 処理の区切り、ツール、最終入出力、プロセス
    C-->>S: セッションごとの状態
    S->>S: 伏せ字にして Snapshot を置き換える
    opt 警告か完了に変わった
      S->>O: 1回だけ通知（15分以内は繰り返さない）
    end
  end
  loop 表示中は2秒ごと
    R->>S: snapshot
    S-->>R: 最新の一覧
  end
```

ログは合計で数 GB になるため、最初は先頭と末尾だけを読み、その後は増えた分だけを読む。

## 3. 状態の移り変わり

主な移り変わりだけを示す。優先順位は[状態の判定](DESIGN.md#4-状態の判定)のとおり。

```mermaid
stateDiagram-v2
  direction LR
  [*] --> 進行中
  進行中 --> 完了: 応答が終わった
  進行中 --> 入力待ち: 質問・権限の確認
  進行中 --> 応答なし: 10分間入出力がない
  進行中 --> 制限中: 利用上限など
  進行中 --> 停止: 利用者が止めた
  進行中 --> 中断: 失敗・異常終了
  停止 --> プロセス残留: 子が30秒残る
  中断 --> プロセス残留: 子が30秒残る
```

どの状態からも、次の指示、回答、自動の再開があれば「進行中」に戻る。「プロセス残留」は、残った子プロセスが消えるか ShoHerd から終了すると解消する。

「衝突警告」は状態とは別で、同じ作業ツリーを2つのセッションが変更しているときに、元の状態に重ねて表示する。

### アプリの更新

```mermaid
stateDiagram-v2
  direction LR
  [*] --> 最新
  最新 --> 新しい版がある: 起動時・1時間ごと・今すぐ確認
  新しい版がある --> 更新中: 「更新して再起動」を押した
  更新中 --> 新しい版がある: 失敗（理由を出す）
  更新中 --> [*]: 入れ替えて開き直す
```

調べられなかったときは状態を変えず、1時間後に調べ直す。監視はどの状態でも続ける。

## 4. 取り消せない操作

画面はパスや PID を送らず、ID だけを送る。対象は Rust が決め、実行の直前にもう一度調べる。

### ゴミ箱に移す

```mermaid
flowchart TD
  A["ゴミ箱アイコンを押す"] --> B["対象の一覧を作って控える<br/>パス・サイズ・更新時刻・inode"]
  B --> C["確認画面<br/>件数・容量・影響・除いた会話"]
  C -->|キャンセル| X["何もしない"]
  C -->|確定| D{"読み取り専用か"}
  D -->|はい| X
  D -->|いいえ| E["使用中になった会話を除く"]
  E --> F{"残りは控えと同じか<br/>決められた場所の中か"}
  F -->|いいえ| Y["中止して理由を表示"]
  F -->|はい| G["OS のゴミ箱へ移す"]
  G --> H["移せたものと<br/>移せなかったものを表示"]
```

### プロセスを終了する

```mermaid
flowchart TD
  A["プロセスを終了する"] --> B{"そのセッション専用の<br/>プロセスか"}
  B -->|共有・不明・終了済み| X["選べない。理由を表示"]
  B -->|はい| C["確認画面<br/>PID・子の数・作業パス"]
  C -->|キャンセル| Z["何もしない"]
  C -->|終了する| D["PID と起動時刻を<br/>1件ずつ調べ直す"]
  D --> E["ハーネス、子の順に<br/>SIGTERM を送る"]
  E --> F{"5秒後に残っているか"}
  F -->|いいえ| G["停止と表示"]
  F -->|はい| H["強制終了を提案"]
  H -->|押した| I["調べ直して SIGKILL"]
  H -->|押さない| J["通常の判定に戻す"]
```

### コマンドと MCP に公開する操作

コマンドと MCP は `Service` を直接使わず、`PublicApi`（`public.rs`）だけを使う。削除とプロセスの終了は、次の3つで防ぐ。

1. `PublicApi` に、その操作がない。`shoherd-cli` から `Service` などを使うと、Clippy（`crates/shoherd-cli/clippy.toml`）が止める。
2. `PublicApi` は、`Service` を読み取り専用で作る。
3. ゴミ箱とシグナルの代わりに、いつも断る部品（`refused.rs`）を渡す。

すべての操作を呼んでも、ファイルとプロセスが変わらないことを `crates/shoherd-e2e/tests/public.rs` で確かめる。コマンドと MCP の道具の名前が決めた一覧と同じことは、`shoherd-cli` の `lib.rs` と `mcp/mod.rs` のテストで確かめる。

アプリの実行ファイルも、`shoherd` という名前か、`mcp` などの引数を付けて呼ぶと、画面を開かずに `shoherd-cli` を動かす（`apps/desktop` の `main.rs`）。画面から MCP に登録するのは、この実行ファイルなので、アプリを更新すると MCP も新しくなる。通る入口は同じ `PublicApi` なので、削除と終了はここでもできない。

MCP（`shoherd mcp`）は、監視を続けず、呼ばれるたびに調べて手放す。会話の中身は結果に入れず、本人だけが読めるファイルに書き出してパスを返す。

```mermaid
sequenceDiagram
  participant A as エージェント
  participant M as shoherd mcp
  participant F as 設定のフォルダの mcp/
  A->>M: get_context（ID）
  M->>M: 記録を読み、秘密の値を伏せる
  M->>F: 全文を書き出す（0600）
  M-->>A: 量、行の範囲、パス
  A->>F: 要る行だけを読む
  A->>M: 接続を閉じる
  M->>F: 書き出したものを消す
```

保存された会話を読む操作は `history.rs` にある。`Archive` が全ツールの会話を1度だけ探し、ID の選択、一覧、発言、コンテキストの読み取りに使い回す。題名の一部は会話ログを読まないと分からないので、一覧に出す分だけを読む。

## 5. テストの構成

状態の移り変わり（通知、終了、ゴミ箱、Codex の対応付け、通信の記録、設定の保存、アプリの更新など）は、実装の前に `specs/` の TLA+ で検査する。

本物の削除と終了は、どのテストでも実行しない。

```mermaid
flowchart LR
  subgraph E2E["E2E（Chrome）"]
    UI1["本物の React"] --> BR["shoherd-e2e<br/>127.0.0.1 の HTTP"]
    BR --> SV1["本物の service・adapters・core"]
    SV1 --> FX[("一時フォルダの<br/>匿名のログ")]
    SV1 --> FK["偽のゴミ箱・終了・通知・<br/>プロセス一覧"]
  end
  subgraph REAL["実機"]
    UI2["本物のアプリ"] --> SV2["本物の service"]
    SV2 --> RD[("実データ（読むだけ）")]
    SV2 --> RO["SHOHERD_READ_ONLY=1<br/>削除と終了を拒否"]
  end
```
