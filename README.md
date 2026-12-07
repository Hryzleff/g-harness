# G Harness

A native desktop GUI harness for [`pi`](https://github.com/earendil-works/pi), the coding agent.
G Harness wraps `pi` in a focused desktop workspace: projects, sessions, model connections,
skills, MCP servers, and local history. It is built with Tauri 2, Rust, React, TypeScript,
and SQLite.

G Harness talks to `pi` only through its real RPC mode. If `pi` is missing, a model key is not
set, or an endpoint is unreachable, the operation fails with a clear error instead of falling
back to mock data.

## Features

- **Native shell** — Tauri 2 desktop app for Windows and macOS with a Rust backend and a
  React 19 / TypeScript frontend.
- **Projects** — attach folders, project rules, skills, MCP servers, and context budgets.
- **Model connections** — provider, API protocol, base URL, API key, and a list of model IDs
  stored in SQLite. Supports OpenAI Chat Completions, OpenAI Responses, Anthropic Messages,
  and Google Gemini.
- **Native thinking levels** — `off`, `minimal`, `low`, `medium`, `high`, and `xhigh`, passed
  to `pi` as `--thinking <level>`.
- **Skills** — read from `~/.pi/agent/skills` and `.pi/skills` in project folders; new project
  skills are written as real `SKILL.md` files. Active skills reach the system prompt with the
  absolute path of their `SKILL.md`, so the agent reads the full text on demand.
- **MCP servers** — real stdio and HTTP servers read from on-disk configs, with health checks,
  enable/disable, and per-session selection.
- **Session memory** — a built-in `search_sessions` tool searches the current and past chats.
- **Local audit** — sessions, messages, tool calls, and audit events live in SQLite.
- **Parallel chats** — every chat has its own stream, transcript and tool approvals; switching
  chats neither cancels a running answer nor answers a pending confirmation.
- **Masking** — credentials, connection strings, bearer tokens, emails, phones, and long personal
  identifiers are masked before they reach a model, the UI, or the log. The categories are
  configurable per project; the long-number rule is off by default.
- **Chat rendering** — Markdown with sanitized links, highlighted code, Mermaid diagrams, sandboxed
  HTML previews, clickable `path/to/file:line` references, grouped read-only tool runs, and native
  image attachments (`png`, `jpg`, `webp`, `gif`). Long chats render through a virtual list.

A fresh database starts empty: on first launch the workspace asks you to add a model connection.

## Requirements

- [`pi`](https://github.com/earendil-works/pi) (`pi-coding-agent`) available as `pi` on `PATH`,
  or set `PI_BIN`.
- Rust stable (1.92 or newer) with Cargo.
- Node.js 20.19+ or 22.12+ with npm.
- Platform tooling for Tauri: WebView2 on Windows, Xcode Command Line Tools on macOS, and a C
  toolchain for bundled SQLite (MSVC Build Tools or MinGW-w64 on Windows).

## Run

```bash
npm install
npm run tauri dev
```

## Build

```bash
npm run build
npm run tauri build
```

## Checks

```bash
npm run check
npm run build
cd src-tauri
cargo fmt --check
cargo clippy --all-targets
cargo test --lib
```

## How it works

G Harness keeps one `pi` process per chat in RPC mode and reuses it across turns. The first prompt
starts the process; later prompts reuse it while the model, thinking level, execution mode, MCP
servers, rules, goal, skills, and project folders stay unchanged. Idle processes are evicted after
`PI_POOL_IDLE_SECS` (900 seconds by default), and a configuration change or chat deletion replaces
the process on the next turn without losing history.

The app also works when launched from a desktop shortcut, where it inherits none of the
terminal's environment: the login-shell `PATH` is probed once and cached, the proxy settings are
recomputed for each spawn, and both are applied to every `pi` process. So `pi`, `node`, `npx`,
and `uvx` resolve and loopback traffic always bypasses the proxy. `PI_BIN` can pin a specific
`pi` binary; if the binary is missing or does not start, the status line says which of the three
reasons applies.

Each chat has an isolated agent directory holding the generated `models.json`, the MCP config,
prompt templates, and the session system prompt. `models.json` stores the `$PI_LLM_API_KEY`
environment reference (pi interpolates `$NAME`); the key itself is passed only in the child
environment plus the protocol variable (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, or
`GEMINI_API_KEY`).

`pi` runs with its working directory set to the project folder and with write, delete, and
arbitrary shell access disabled. An optional warm spare (`pi_warm_spare=1`, off by default) keeps
one extra configured process ready for the newest working directory. The full RPC contract is
documented in [`docs/pi-rpc.md`](docs/pi-rpc.md).

Local data lives in the platform app-data directory:

- Windows: `%APPDATA%\io.github.hryzleff.gharness\`
- macOS: `~/Library/Application Support/io.github.hryzleff.gharness/`

The database file is `g-harness.db`.

## License

MIT — see [LICENSE](LICENSE).
