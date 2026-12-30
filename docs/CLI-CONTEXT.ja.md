# `shoherd context`

[English](../CLI-CONTEXT.md) | 日本語

1つのセッションで、今エージェントに送っている量を JSON で出します。アプリの「送っている内容」と同じ読み取りを使い、量だけを出します。手元のファイルを読むだけで、何も書きません。

```sh
shoherd context --session-id <ID> --json
```

`--json` は必須です。出力の形は JSON だけです。

## セッションの指定

`<ID>` は、ツール自体のセッション ID か、`<ツール>:<ID>` です。後者は、アプリと `shoherd watch --json` の `id` と同じ形です。`<ツール>` は `claude-code`、`codex`、`agy`、`grok`、`opencode` のどれかです。

- 古いセッションも探します。動いていたり、一覧に出ていたりする必要はありません。
- ツールの場所は、ShoHerd の設定と、`shoherd watch` と同じ環境変数に従います。設定で監視を切ったツールは読みません。
- 同じツールの同じ ID の記録が複数あるとき（アカウントを写した場合）は、アプリと同じく、最後に書かれたものを読みます。
- Claude Code、Codex、OpenCode のサブエージェントのセッションは、アプリの一覧と同じく探しません。agy と Grok のサブエージェントは除かないので、その ID を指定すると要約が出ます。
- 圧縮した Codex の記録（`.jsonl.zst`）は、アプリの一覧と同じく探しません。
- アーカイブした OpenCode のセッションは、アプリの一覧には出ませんが、探します。

## 出力

```json
{
  "schemaVersion": 1,
  "harness": "codex",
  "sessionId": "00000000-0000-0000-0000-0000000000a1",
  "total": { "tokens": 900, "source": "recorded" },
  "limit": { "tokens": 4000, "source": "recorded" },
  "estimate": "share-of-recorded-total",
  "categories": [
    { "kind": "tools", "estimatedTokens": 0, "count": 0, "recorded": false, "sent": true, "categories": [] },
    { "kind": "system", "estimatedTokens": 0, "count": 0, "recorded": false, "sent": true, "categories": [] },
    {
      "kind": "messages", "estimatedTokens": 900, "count": 3, "recorded": true, "sent": true,
      "categories": [
        { "kind": "remarks", "estimatedTokens": 600, "count": 2, "recorded": true, "sent": true, "categories": [] },
        { "kind": "results", "estimatedTokens": 300, "count": 1, "recorded": true, "sent": true, "categories": [] }
      ]
    }
  ],
  "tools": [
    { "name": "Shell", "definitions": 0, "definitionEstimatedTokens": 0, "calls": 1, "callEstimatedTokens": 300 }
  ]
}
```

### 記録された値と目安

| 項目 | 意味 |
|---|---|
| `total.tokens`、`limit.tokens` | ツールが記録に書いた値です。なければ `null` で、`"source": "unavailable"` になります。Claude Code と OpenCode は上限を記録しません。圧縮の直後は、合計が分からないことがよくあります。 |
| `estimatedTokens`、`definitionEstimatedTokens`、`callEstimatedTokens` | 常に目安です。項目ごとやツールごとの量を記録するツールはありません。 |
| `estimate` | `share-of-recorded-total` は、記録された合計を文字数で割り振ったものです。`text-length` は、合計がないので文字数から数えたものです（英数字は約4文字、ほかは1文字で1トークン）。 |

項目の目安を足しても、`total.tokens` と同じになるとは限りません。

- 目安は切り捨てます。
- `tools` と `system` のほかは、件数が 0 の項目を、量があっても出しません。返事の文がない思考などです。その分は、どの項目にも現れません。

画像と思考はどのツールのものでもないので、`tools` の合計は `categories` より少ないことがあります。

### 項目

`kind` は `tools`、`system`、`instructions`、`summary`、`skills`、`messages`、`past-summaries` と、`messages` の中の `remarks`、`results`、`added` です。`count` は件数です。

- `tools` と `system` は常に送られます。`"recorded": false` は、記録に残っていないという意味で、空だという意味ではありません。
- `past-summaries` は、もう送られていません（`"sent": false`、0 トークン）。

### ツール

ツール名ごとに1行で、名前の順に並びます。`definitions` は送っている内容にあるツールの定義の数、`calls` は今も送っている呼び出しの数です。名前がないか、ツール名に見えないものは `(unknown)` になります。

## 出さないもの

会話の文、ツールの引数と結果、項目の題、ファイルのパス、プロジェクト名、セッションの題は、標準出力にもエラーにも出しません。セッション ID とツール名は出ます。ツール名から、使っている MCP サーバーが分かることがあるので、出力を共有する前に確かめてください。

## エラー

終了コード 1 で終わり、標準エラーに1行の JSON を出します。標準出力には何も出しません。

```json
{"error":{"candidates":["claude-code:abc","codex:abc"],"code":"session-ambiguous","message":"more than one tool has this ID; pass one of: claude-code:abc, codex:abc"}}
```

| `code` | 意味 |
|---|---|
| `session-not-found` | この ID のセッションがありません |
| `session-ambiguous` | 複数のツールに同じ ID があります。指定するものが `candidates` に並びます |
| `unsupported-provider` | `<ツール>` が5つのどれでもありません |
| `provider-disabled` | ShoHerd の設定で、そのツールの監視を切っています |
| `invalid-session-id` | ID に使わない文字があります |
| `session-unreadable` | ツールのデータを読めません |

agy や OpenCode の DB に、`-wal` ファイルがあって `-shm` ファイルがないと（途中で止まったプロセスが残すことがあります）、`session-unreadable` になります。読むにはツールのフォルダにファイルを作る必要があり、ShoHerd はそれをしないためです。ID だけを指定したときは、ほかに当てはまるセッションがない場合にだけ知らせます。そのため、存在しない ID でもこのエラーになることがあります。

コマンドの引数の誤りは、終了コード 2 で、文章で知らせます。
