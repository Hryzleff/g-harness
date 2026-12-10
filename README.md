<p align="center">
  <img src="docs/assets/icon.png" width="96" height="96" alt="G Harness" />
</p>

<h1 align="center">G Harness</h1>

<p align="center">
  A native desktop harness for the <a href="https://github.com/earendil-works/pi"><code>pi</code></a> coding agent.
</p>

<p align="center">
  <a href="https://github.com/Hryzleff/g-harness/releases">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="#architecture--docs">Architecture</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="#verification">Verification</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/shot-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/shot-light.png" />
    <img src="docs/assets/shot-light.png" width="100%" alt="A project chat with an approved write tool call, a learning proposal and the sidebar" />
  </picture>
</p>

G Harness puts `pi` in a desktop workspace: projects with rules and skills, parallel chats,
model connections, MCP servers, and local history. It is Tauri 2 + Rust on the inside, React 19 +
TypeScript on the outside, and one SQLite file underneath.

It talks to `pi` only through its real RPC mode. A missing `pi`, an unset key or an unreachable
endpoint fails with a readable error; nothing is replaced by demo data.

## Features

- **Native shell** — a Rust backend, a React frontend, and no browser tab pretending to be an app.
- **Projects** — folders, rules, skills, MCP servers, context budgets, and a profile with a
  default connection, model, thinking level and execution mode.
- **Parallel chats** — each chat owns its stream, transcript and tool approvals; switching chats
  neither cancels a running answer nor answers a pending confirmation.
- **Real tools, really gated** — `read`, `grep`, `find`, `ls`, `edit`, `write` and `bash` run
  through the installed `pi`. A generated permission extension resolves every path with
  `realpathSync`, refuses symlink and parent escapes, and asks for confirmation in `manual` and
  `smart`; the four modes (`readonly`, `manual`, `smart`, `auto`) decide what `pi` may even see.
- **Model connections** — OpenAI Chat Completions, OpenAI Responses, Anthropic Messages and
  Google Gemini, stored locally with their model lists.
- **Skills and `/learn`** — global, project and read-only repo skills reach the system prompt as
  metadata plus the absolute path of their `SKILL.md`. `/learn` reviews the session and applies
  validated rules, skills and prompts into G Harness-owned stores only.
- **MCP servers** — an owned SQLite catalog with JSON import, health checks, per-session
  selection, and an optional codemode exposure that keeps tool schemas out of the prompt.
- **Masking** — credentials, connection strings, tokens, emails, phones and long personal
  identifiers are masked before they reach a model, the UI or the log.
- **Drag and drop** — drop files or images onto the window to attach them; the backend stats each
  path, so a folder or a vanished file is refused with a reason instead of silently attaching.
- **Two themes, two languages** — Ink & Paper and Graphite & Bone, English (default) and Russian, all persisted in SQLite.

## Measured

Numbers below were measured on the release build in this repository, not estimated.

| Metric | Value |
| --- | --- |
| Release binary, Windows x64 | 8.1 MB (8,445,952 bytes) |
| Idle RAM, app process | 31 MB |
| Idle RAM, app + 6 WebView2 processes | 417 MB |
| Local accounts | 0 — there is no accounts table and no sign-in |
| Local storage | one SQLite database, `g-harness.db` (with its `-wal`/`-shm` sidecars) |
| `npm run verify:harness` | 18 live scenarios, 15 s |
| `npm run verify:gui` | full UI drive through CDP (including live EN/RU switch), 15 s |
| `cargo test --lib` / `npm test` | 329 Rust unit tests / 278 frontend tests |

## Install

### Windows

Download the installer from [Releases](https://github.com/Hryzleff/g-harness/releases) and run it.
The standalone `pi` runtime is bundled inside the installer (no Node.js or CLI setup required);
WebView2 is downloaded automatically when missing.

### macOS

Download the `.dmg` from the same page; macOS 11.0 or newer. The standalone `pi` runtime is
bundled inside the `.app`. The build is not notarized, so Gatekeeper asks for confirmation:
right-click the app and choose **Open** once.

Set `PI_BIN` only if you want to override the bundled runtime with a custom binary.

## Build from source

```bash
git clone https://github.com/Hryzleff/g-harness.git
cd g-harness
npm install
npm run stage:pi
npm run tauri build
```

Requirements:

- Rust stable 1.92+ with Cargo.
- Node.js 20.19+ or 22.12+.
- Platform tooling for Tauri: WebView2 on Windows, Xcode Command Line Tools on macOS, and a C
  toolchain for bundled SQLite.
- `npm run stage:pi` downloads and SHA256-verifies the official standalone `pi` runtime into
  `src-tauri/resources/pi/` for bundling (or have `pi` on `PATH` / `PI_BIN` during `tauri dev`).

For development:

```bash
npm run tauri dev
```

## Verification

```bash
npm run check
npm test
npm run build
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
npm run verify:harness
cargo build --release --features tauri/custom-protocol --manifest-path src-tauri/Cargo.toml
npm run verify:gui
```

`verify:harness` runs 18 live scenarios against the real `pi` runtime, the real permission
extension and the real `g-harness --mcp-memory` server: the full system prompt, loopback context
metadata, session memory over MCP, sandbox containment in `smart` and `auto`, execution modes and
live mid-turn mode switching, pool reuse with turn attachments, thinking levels and per-step thought
segments, live checklist updates and reminders, multi-turn reuse with intermediate text, hermetic
isolation, the `/learn` round trip, and four codemode scenarios.

`verify:gui` launches the release binary, attaches to its WebView2 over CDP and drives the real
UI: model connection, project, a write approval, the file on disk, `/learn`, applying the
proposal, the refreshed project settings, the next live request carrying the new rule, and a
dropped file landing in the composer.

Both commands talk only to `127.0.0.1` mock models. A missing `pi` or binary is a hard failure,
never a skip.

## Architecture & Docs

One `pi` process per chat runs in RPC mode and is reused across turns while the model, thinking
level, mode, MCP selection, rules, skills and folders stay unchanged. Each chat gets an isolated
agent directory holding its generated `models.json`, MCP config, prompt templates, permission
extension and session prompt; the directory is forced on the child through both
`PI_CODING_AGENT_DIR` and `--agent-dir`, so an inherited value cannot leak another harness's
configuration. The API key travels in the child environment only.

G Harness owns its customization state: it reads its own config directory and each attached
project's `.g-harness/` folder, never `~/.pi`, `.pi/`, `AGENTS.md` or `CLAUDE.md`.

- [`docs/pi-rpc.md`](docs/pi-rpc.md) — the RPC contract G Harness targets.
- [`scripts/capture-readme-shots.mjs`](scripts/capture-readme-shots.mjs) — regenerates every
  screenshot in this README from the release build, asserting the live palette first.
- [`scripts/make-icon-master.py`](scripts/make-icon-master.py) — rebuilds the icon master and the
  derived `src-tauri/icons` source from `assets/logo-source.jpg`.

Local data lives in the platform app-data directory (`%APPDATA%\io.github.hryzleff.gharness\` on
Windows, `~/Library/Application Support/io.github.hryzleff.gharness/` on macOS). Set
`G_HARNESS_CONFIG_DIR` to run against an isolated directory.

## License

MIT — see [LICENSE](LICENSE).
