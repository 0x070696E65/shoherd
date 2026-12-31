# `shoherd context`

English | [日本語](docs/CLI-CONTEXT.ja.md)

Summarizes what is being sent to the agent in one session, as JSON. It uses the same readers as the "what the agent is being sent" view in the app, and reports amounts only. It reads local files and writes nothing.

```sh
shoherd context --session-id <ID> --json
```

`--json` is required. JSON is the only format.

## Selecting a session

`<ID>` is the tool's own session ID, or `<tool>:<ID>` as used by the app and by `shoherd watch --json` (the `id` field). `<tool>` is `claude-code`, `codex`, `agy`, `grok`, or `opencode`.

- Sessions are found however old they are. The session does not have to be running or listed.
- The tool locations follow ShoHerd's settings and the same environment variables as `shoherd watch`. Tools turned off in the settings are not read.
- If several logs have the same tool and ID (copied accounts), the one written last is read, as in the app.
- Claude Code, Codex, and OpenCode subagent sessions are not found, as in the app's list. agy and Grok subagents are not filtered out: the ID of one returns its summary.
- Compressed Codex logs (`.jsonl.zst`) are not found, as in the app's list.
- Archived OpenCode sessions are found, although the app's list does not show them.

## Output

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

### Recorded and estimated values

| Field | Meaning |
|---|---|
| `total.tokens`, `limit.tokens` | Values the tool wrote to its log. `null` with `"source": "unavailable"` when there is none. Claude Code and OpenCode do not record a limit. Right after a compaction the total is often unknown. |
| `estimatedTokens`, `definitionEstimatedTokens`, `callEstimatedTokens` | Always estimates. No tool records amounts per category or per tool. |
| `estimate` | `share-of-recorded-total`: the recorded total divided in proportion to text length. `text-length`: counted from text length because there is no total (about 4 ASCII characters or 1 other character per token). |

The category estimates do not always add up to `total.tokens`:

- Estimates are rounded down.
- Except for `tools` and `system`, a category with no items is not listed, even when it has an estimated size. Thinking with no reply text is one example. Its share of the total then appears in no category.

Images and thinking belong to no tool, so `tools` can add up to less than `categories`.

### Categories

`kind` is one of `tools`, `system`, `instructions`, `summary`, `skills`, `messages`, `past-summaries`, and, inside `messages`, `remarks`, `results`, `added`. `count` is the number of items.

- `tools` and `system` are always sent. `"recorded": false` means the log does not contain them, not that they are empty.
- `past-summaries` are no longer sent (`"sent": false`, 0 tokens).

### Tools

One row per tool name, sorted by name. `definitions` counts the tool's definition in what is sent; `calls` counts the calls still being sent. A name that is missing or does not look like a tool name is reported as `(unknown)`.

## What is left out

Conversation text, tool arguments and results, item titles, file paths, project names, and session titles are never written, to standard output or in errors. The output does contain the session ID and tool names. Tool names can show which MCP servers you use, so check them before sharing the output.

## Errors

The command exits with status 1 and writes one line of JSON to standard error. Standard output stays empty.

```json
{"error":{"candidates":["claude-code:abc","codex:abc"],"code":"session-ambiguous","message":"more than one tool has this ID; pass one of: claude-code:abc, codex:abc"}}
```

| `code` | Meaning |
|---|---|
| `session-not-found` | No session has this ID |
| `session-ambiguous` | Several tools have this ID; `candidates` lists what to pass |
| `unsupported-provider` | `<tool>` is not one of the five |
| `provider-disabled` | The tool is turned off in ShoHerd's settings |
| `invalid-session-id` | The ID has characters that IDs do not use |
| `session-unreadable` | The tool's data could not be read |

An agy or OpenCode database that has a `-wal` file but no `-shm` file, as a stopped process can leave it, is reported as `session-unreadable`. Reading it would mean creating a file in the tool's folder, which ShoHerd does not do. When only an ID is given, this is reported only if no other session matches. It can then appear for an ID that does not exist.

Invalid command-line options exit with status 2 and print plain text.
