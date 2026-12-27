# ShoHerd

English | [日本語](README.ja.md)

![ShoHerd listing coding agent sessions with their status, elapsed time, and a conflict warning](docs/images/hero.png)

ShoHerd is a local app for keeping an eye on AI coding agents such as Claude Code, Codex, Antigravity, and Grok. It shows their sessions, disk usage, agent memory, and conversation history in one place. The name comes from "herd": it keeps your herd of agents in view.

It targets macOS and Linux. Monitoring only reads each tool's data. It never modifies that data or sends your conversations anywhere. It contacts the outside for two things only: DNS, with IP addresses and candidate host names, to show who a session is talking to, and GitHub, to check for new versions of ShoHerd (you can turn this off in Settings). If you ask ShoHerd to create a completion sound or a menu bar icon, only the description you type (and the current draft when you refine an icon) goes to the CLI you choose: Claude Code, Codex, or Antigravity.

## What it does today

v0.1 is under development and has not been released yet. The macOS app and the CLI can do the following.

- **Sessions:** Lists running sessions and recently active ones (the last 24 hours by default; you can change this in Settings), with their status, a summary of the work, and CPU and memory use. It notifies you about sessions that stop responding, leftover processes, interruptions, and sessions changing the same working tree at the same time. From a row you can open the original tool or end the session's processes. CLI sessions that have already ended resume in a terminal.
- **Context and network:** Open a session's row to see what is being sent to the agent right now, and its network traffic: the host, what it was for, bytes sent and received, and how long it took. You can export the traffic to a log file. Byte counts are available on macOS only, and only for the time ShoHerd was running.
- **Storage:** Shows the size of folders created by agents and of the data each tool keeps.
- **Agent memory and conversation history:** Totals disk usage per directory.
- **Cleanup:** Moves folders that agents created (such as `node_modules`, `target`, and worktrees), agent memory, and conversation history you no longer need to the system Trash. It never deletes anything permanently.
- **Menu bar:** Stays in the menu bar (the tray on Linux) and keeps monitoring after you close the window.
- **Updates:** Tells you when a new version is available. It is installed only when you press “Update and restart”.
- **`shoherd watch`:** Shows the same monitoring results in the terminal.

Moving items to the real Trash and ending real processes have not been verified, because our development rules forbid running them. Linux is covered by automated tests only and has not been tried on a real desktop.

Logs are read from `~/.claude/projects` and `~/.codex/sessions`. If `CLAUDE_CONFIG_DIR` or `CODEX_HOME` is set, that location is used instead.

## Development

You need Rust (at least the `rust-version` in `Cargo.toml`), Node.js, and pnpm. On Linux, also install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#linux).

```sh
pnpm install
pnpm dev                                 # Start the desktop app
cargo run --bin shoherd -- status        # Show where logs were found (--json for JSON)
cargo run --bin shoherd -- watch --once  # Print the monitoring results once
pnpm check                               # Lint, type check, formatting, clippy, tests, and E2E
pnpm lint                                # Lint the UI code only (oxfmt, oxlint, fallow)
pnpm format                              # Format the UI code with oxfmt
pnpm specs                               # Check state transitions with TLA+ (requires Java)
pnpm deny                                # Check Rust dependencies for vulnerabilities and licenses (cargo-deny)
pnpm --filter desktop libraries          # Rebuild the in-app list of library licenses after changing dependencies
pnpm app                                 # Quickly build a local .app and relaunch it (macOS)
pnpm build --bundles app                 # Build the release macOS .app
```

Keep `pnpm dev` running while you develop. UI changes appear as soon as you save, and Rust changes rebuild and restart the app in a few seconds. It uses your real sessions and settings, and quitting the app also stops `pnpm dev`. Only one copy of ShoHerd can run at a time, so quit the `.app` version first.

Use `pnpm app` to check things that need a real `.app`, such as notifications and starting at login. Run `pnpm check` before you push.

The E2E tests in `pnpm check` use Google Chrome and WebKit. Run `pnpm --filter desktop exec playwright install webkit` once before the first run.

## Layout

| Path | Purpose |
|---|---|
| `crates/shoherd-core` | Types, status rules, and masking of secrets |
| `crates/shoherd-adapters` | Reading each tool's local data |
| `crates/shoherd-service` | Monitoring, settings, and the open, end, and Trash operations |
| `crates/shoherd-cli` | The `shoherd` command |
| `crates/shoherd-e2e` | Anonymous test data and a server that connects the UI to it |
| `apps/desktop` | Desktop app (Tauri v2 + React) |
| `locales` | Text in nine languages, shared by the UI and notifications |
| `specs` | TLA+ specs for alerts, the menu bar badge and animation, manual sorting, ending processes, Trash, matching Codex processes, and releasing the closed window |
| `.agents/skills` | Instructions for AI agents working on this repository (`.claude` links to `.agents`) |
| `docs` | [Concept](docs/README.md), [requirements](docs/REQUIREMENTS.md), [architecture diagrams](docs/ARCHITECTURE.md), [design](docs/DESIGN.md), [tech stack](docs/TECH-STACK.md), [release plan](docs/RELEASE.md), [progress](docs/PROGRESS.md), and [UI mock](docs/mock/index.html), all in Japanese |

When trying the app against real data, set `SHOHERD_READ_ONLY=1` and start the executable directly. This disables moving items to the Trash and ending processes.

To change the icon, edit `apps/desktop/app-icon.svg` and regenerate the images in `src-tauri/icons` with `pnpm --filter desktop tauri icon app-icon.svg`.

## License

[MIT](LICENSE). ShoHerd is an unofficial project and is not affiliated with or endorsed by Anthropic, OpenAI, Google, T3 Tools, cmux, Herdr, or Orca. Product names belong to their owners. Their logos are not included in this repository: on macOS the app shows the icons of the tools installed on your computer.
