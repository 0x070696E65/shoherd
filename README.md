<p align="center"><img src="apps/desktop/app-icon.svg" width="120" alt=""></p>

<h1 align="center">ShoHerd</h1>

<p align="center">Your agents are busy. Do you know what they're doing?</p>

<p align="center"><a href="https://shoherd.pages.dev/"><b>shoherd.pages.dev</b></a></p>

<p align="center">
  <a href="https://github.com/hukusuke1007/shoherd/releases/latest"><img src="https://img.shields.io/github/v/release/hukusuke1007/shoherd?label=release" alt="latest release"></a>
  <a href="https://github.com/hukusuke1007/shoherd/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/hukusuke1007/shoherd/ci.yml?branch=main&label=CI" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="license: MIT"></a>
  <a href="#install"><img src="https://img.shields.io/badge/macOS-supported-blue" alt="macOS: supported"></a>
  <a href="#install"><img src="https://img.shields.io/badge/Linux-preview-blue" alt="Linux: preview"></a>
</p>

<p align="center">
  <a href="#supported-tools"><img src="https://img.shields.io/badge/Claude_Code-supported-blueviolet" alt="Claude Code: supported"></a>
  <a href="#supported-tools"><img src="https://img.shields.io/badge/Codex-supported-blueviolet" alt="Codex: supported"></a>
  <a href="#supported-tools"><img src="https://img.shields.io/badge/Antigravity-supported-blueviolet" alt="Antigravity: supported"></a>
  <a href="#supported-tools"><img src="https://img.shields.io/badge/Grok_Build-supported-blueviolet" alt="Grok Build: supported"></a>
  <a href="#supported-tools"><img src="https://img.shields.io/badge/OpenCode-supported-blueviolet" alt="OpenCode: supported"></a>
</p>

<p align="center">
  English |
  <a href="docs/readme/README.ja.md">日本語</a> |
  <a href="docs/readme/README.zh-Hans.md">简体中文</a> |
  <a href="docs/readme/README.zh-Hant.md">繁體中文</a> |
  <a href="docs/readme/README.ko.md">한국어</a> |
  <a href="docs/readme/README.es.md">Español</a> |
  <a href="docs/readme/README.fr.md">Français</a> |
  <a href="docs/readme/README.it.md">Italiano</a> |
  <a href="docs/readme/README.pt.md">Português</a>
</p>

---

## What is ShoHerd?

**Run a few coding agents at once, and you quickly lose track of who is doing what.**

Is it making progress, or is it stuck? What did it read, and what did it connect to? Where did this folder come from?

ShoHerd makes the work you hand off to agents visible again.

- **Work:** what each session is doing right now, and which one needs you
- **Context:** what it has loaded, and where the tokens go
- **Network:** what it talks to, and how much data moves
- **Conversations and memory:** what it records, and what it remembers
- **Files:** what it creates, and how much space it takes

It works with Claude Code, Codex, Antigravity, Grok, and OpenCode. You don't have to change how you use them, and ShoHerd never sends your conversations anywhere.

<p align="center"><img src="docs/images/sessions.en.webp" alt="ShoHerd listing coding agent sessions with their status, elapsed time, and a conflict warning"></p>

It is a desktop app for macOS and Linux that stays in the menu bar, plus a `shoherd` command. Everything runs on your machine. There is no account and no telemetry.

**[Download for macOS](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg)** (Apple silicon). For Linux and other ways to install, see [Install](#install).

## What you can do

### Find the session that needs you

- See each session's status, what it is working on, elapsed time, tokens, and CPU, GPU (macOS), and memory use.
- Get notified when a session is waiting for your permission or answer, stops responding, is interrupted, leaves processes behind, or changes the same working tree as another session. Notifications for waiting and completed sessions, and completion sounds, can each be switched on and off.
- Click a session's title to jump to the tool it runs in. A CLI session that has already ended resumes in a new terminal.
- End the processes of a session that is stuck.

### See what the agent is being sent

![A session's context, split into tool definitions, instruction files, messages, and more, with the size of each](docs/images/context.en.webp)

Expand a session to see its current context: tool definitions, the system prompt, instruction files, summaries, and messages, with an estimate of how many tokens each takes. You can also open the full text in your editor.

### See who it is talking to

![A session's network traffic with the host, purpose, bytes sent and received, and time taken](docs/images/network.en.webp)

The Network tab lists requests to models, MCP servers, websites, and hosts reached by commands, with the bytes sent and received and the time taken. You can export the list to a log file.

### Get your disk space back

![Storage used by agents, listing the folders they created from largest to smallest](docs/images/storage.en.webp)

Agents leave behind `node_modules`, build output, worktrees, and old conversations. ShoHerd finds them, shows their size, and moves the ones you choose to the Trash. Only OpenCode conversations, which cannot go to the Trash, are deleted permanently, one at a time and after you confirm. To see only what one session created, expand it and open its Storage tab.

### Know without looking

While an agent is working, the sheep in the menu bar walks. The more CPU, GPU, and memory the sessions use, the faster it goes. You can describe an icon or a completion sound in words and have Claude Code, Codex, or Antigravity make it for you.

The app and the `shoherd` command are available in English, French, Italian, Japanese, Korean, Portuguese, Spanish, and Chinese (Simplified and Traditional).

## Supported tools

| Tool | Sessions, context, and network | History | Agent memory |
|---|---|---|---|
| Claude Code (CLI) | Yes | Yes | Yes |
| Codex (CLI and the ChatGPT app) | Yes | Yes | Yes |
| Antigravity (`agy` CLI and app) | Yes | Yes | Not yet |
| Grok Build (CLI) | Yes, without tool definitions | Yes | Yes |
| OpenCode 2 (CLI) | Yes, without the system prompt and tool definitions | Yes | Yes |

Sessions started from T3 Code, cmux, Orca, or Herdr are listed under that app, and clicking the title takes you there. Sessions started in the Claude desktop app are not listed, because some of them run in the cloud and leave no record on your machine.

## Install

### macOS

You need a Mac with Apple silicon. Download [ShoHerd.dmg](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg), open it, and drag ShoHerd to your Applications folder. ShoHerd tells you when a new version is available.

ShoHerd finds your tools' data on its own, including locations set with `CLAUDE_CONFIG_DIR` and `CODEX_HOME`. You can add other locations and accounts in Settings.

### Install with a command

```sh
curl -fsSL https://raw.githubusercontent.com/hukusuke1007/shoherd/main/install.sh | sh
```

On macOS, this installs the app and the `shoherd` command. On Linux (x64 and arm64), it installs only the `shoherd` command. It never asks for your password. Run it again to update. If you only want the command on macOS, end the line with `| sh -s -- --cli-only`.

### Build from source

You need [Rust](https://rustup.rs) 1.92 or later, [Node.js](https://nodejs.org) 24 or later, [pnpm](https://pnpm.io), and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
git clone https://github.com/hukusuke1007/shoherd.git
cd shoherd
pnpm install
pnpm build --bundles app                               # macOS
cargo install --locked --path crates/shoherd-cli       # The shoherd command
```

Then move `target/release/bundle/macos/ShoHerd.app` to your Applications folder. There is no Linux package of the app yet, so start it with `pnpm dev` for now.

### Command line

The `shoherd` command shows the same sessions in a terminal.

```sh
shoherd watch           # Keep showing sessions (--once to print once, --json for JSON)
shoherd status          # Show where each tool's data was found
shoherd context --session-id <ID> --json  # Amounts sent in one session, without contents
```

`shoherd context` prints JSON with token amounts and tool names, without conversation contents. See [CLI-CONTEXT.md](CLI-CONTEXT.md) for the output, errors, and limits.

## Privacy

ShoHerd only reads your tools' data. It changes that data only when you ask it to, by moving something to the Trash, or by deleting an OpenCode conversation, logging in, or logging out through the tool's own CLI. API keys and tokens are masked on screen.

Your conversations and settings are not sent to any ShoHerd server, because there isn't one. ShoHerd connects to the outside only in these cases:

| When | Where | What is sent |
|---|---|---|
| Showing who a session is talking to | Your DNS server | IP addresses and candidate host names |
| Checking for a new version at launch and every hour, and downloading it when you choose to update | GitHub | Only the request for the file, not even your current version. You can turn the automatic check off in Settings |
| Creating an icon or a sound | The tool you choose: Claude Code, Codex, or Antigravity | The description you type, and the current draft when you refine an icon |
| Logging in or out from Settings | The tool's own CLI connects to its service | Whatever that CLI sends |

ShoHerd keeps its own settings in `~/Library/Application Support/app.product.shoherd` on macOS and `~/.config/shoherd` on Linux.

## Known limits

- The tools do not document how they store their data, so an update to a tool can stop part of ShoHerd from working until ShoHerd catches up.
- OpenCode does not record when it asks for your permission. ShoHerd shows a session as waiting when a command or file change has not started after a few seconds. It cannot tell when a web page or an MCP server needs permission.
- OpenCode runs all its sessions in one background process, so ShoHerd cannot end them one at a time.
- Bytes sent and received are measured on macOS only, and only while ShoHerd is running.
- On Linux, the app has been tried on Ubuntu 26.04 (GNOME, arm64) in a virtual machine. x64, computers with a GPU, and other desktops have not been tried.

## Contributing

Run `pnpm install` and `pnpm dev` to start the app from source. [CONTRIBUTING.md](CONTRIBUTING.md) covers the checks to run, the repository layout, and the design documents.

## License

[MIT](LICENSE). The licenses of the libraries it uses are listed in the app under Settings > About.

ShoHerd is an unofficial project and is not affiliated with or endorsed by Anthropic, OpenAI, Google, xAI, OpenCode, T3 Tools, cmux, Herdr, or Orca. Product names and logos belong to their owners and are not covered by the MIT License. On macOS, the app shows the icons of the tools installed on your computer.

The name comes from "herd": it keeps your herd of agents in view.
