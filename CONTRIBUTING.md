# Contributing to ShoHerd

English | [日本語](docs/CONTRIBUTING.ja.md)

## Set up

You need Rust (at least the `rust-version` in `Cargo.toml`), Node.js, pnpm, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
pnpm install
pnpm --filter desktop exec playwright install webkit    # For the E2E tests, once
pnpm dev
```

Keep `pnpm dev` running while you develop. UI changes appear as soon as you save, and Rust changes rebuild and restart the app in a few seconds. Quitting the app also stops `pnpm dev`. Only one copy of ShoHerd can run at a time, so quit the `.app` version first.

`pnpm dev` uses your real sessions and settings. To make sure nothing is moved to the Trash and no process is ended, run `SHOHERD_READ_ONLY=1 pnpm dev`. An app opened from Finder does not receive the variable.

## Check your change

Run `pnpm check` before you push. Its E2E tests use WebKit and Google Chrome.

| Command | What it does |
|---|---|
| `pnpm check` | Lint, type check, formatting, clippy, tests, and E2E |
| `pnpm lint` | Lint the UI code only (oxfmt, oxlint, fallow) |
| `pnpm format` | Format the UI code with oxfmt |
| `pnpm specs` | Check state transitions with TLA+ (requires Java) |
| `pnpm deny` | Check Rust dependencies for vulnerabilities and licenses (cargo-deny) |
| `pnpm --filter desktop libraries` | Rebuild the in-app list of library licenses. Run it after changing dependencies |
| `pnpm app` | Quickly build a local `.app` and relaunch it (macOS). Use it to check notifications and opening at login |
| `pnpm build --bundles app` | Build the release `.app` (macOS) |

To try the command without installing it, run `cargo run --bin shoherd -- watch --once`.

Do not put real session logs, conversation text, secrets, or personal paths in code, tests, or screenshots. The E2E tests run on made-up data from `crates/shoherd-e2e`. Tests must never move real files to the Trash or end real processes.

When behavior changes, update the documents too. `README.md` has a version in each of the app's nine languages (`docs/readme/README.<language>.md`), and `CONTRIBUTING.md` has a Japanese version (`docs/CONTRIBUTING.ja.md`). Keep the content of all versions the same. The badges and links at the top are shared by every README.

## Layout

| Path | Purpose |
|---|---|
| `crates/shoherd-core` | Types, status rules, and masking of secrets |
| `crates/shoherd-adapters` | Reading each tool's local data |
| `crates/shoherd-service` | Monitoring, settings, updates, and the open, end, and Trash operations |
| `crates/shoherd-cli` | The `shoherd` command |
| `crates/shoherd-e2e` | Made-up test data and a server that connects the UI to it |
| `apps/desktop` | Desktop app (Tauri v2 + React) |
| `apps/lp` | [Official website](https://shoherd.pages.dev) ([usage in Japanese](apps/lp/README.md)) |
| `locales` | Text in nine languages, shared by the UI and notifications |
| `specs` | TLA+ specs for state transitions such as alerts, updates, and moving items to the Trash |
| `.agents/skills` | Instructions for AI agents working on this repository (`.claude` links to `.agents`) |
| `docs` | Design documents, in Japanese |

The documents in `docs` are the [concept](docs/README.md), [requirements](docs/REQUIREMENTS.md), [architecture diagrams](docs/ARCHITECTURE.md), [design](docs/DESIGN.md), [tech stack](docs/TECH-STACK.md), [release plan](docs/RELEASE.md), [progress](docs/PROGRESS.md), and [UI mock](docs/mock/index.html).

To change the app icon, edit `apps/desktop/app-icon.svg` and regenerate the images in `src-tauri/icons` with `pnpm --filter desktop tauri icon app-icon.svg`, and the logos in `logos` with `pnpm --filter desktop icons:logo`.
