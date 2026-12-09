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
- **Projects** — attach folders, project rules, skills, MCP servers, context budgets, and a
  profile with default connection, model, thinking level, execution mode, and built-in tool
  overrides.
- **Model connections** — provider, API protocol, base URL, API key, and a list of model IDs
  stored in SQLite. Supports OpenAI Chat Completions, OpenAI Responses, Anthropic Messages,
  and Google Gemini.
- **Real agent tools** — `read`, `grep`, `find`, `ls`, `edit`, `write`, and `bash` through the
  installed `pi`. Four execution modes: `readonly`, `manual`, `smart` (default), and `auto`.
  `readonly` removes `edit`/`write`/`bash` at the pi tool gate; every other mode grants them
  and relies on the permission extension for confirmation.
- **Hard path sandbox** — the Rust bridge computes canonical write/read allowlists for the
  attached project folders, the session workspace, active `SKILL.md` directories, and the files
  attached to the current turn. The permission extension resolves every path with
  `realpathSync`, rejects symlink and parent escapes, and keeps `runtime/pi/<session>/agent`,
  the pi session files, the SQLite database, and their parents out of every list in every mode,
  including `auto`.
- **Native `/learn`** — a builtin slash command reviews the session, returns a fenced
  `learning-proposal`, and applies validated rules/skills/prompts into G Harness-owned stores
  after the user clicks “Применить изменения”. No `~/.pi` prompt is read or written.
- **Native thinking levels** — `off`, `minimal`, `low`, `medium`, `high`, and `xhigh`, passed
  to `pi` as `--thinking <level>`. `models.json` declares `reasoning: true` plus context/output
  limits, so pi keeps the requested level instead of clamping it to `off`.
- **Skills** — managed in G Harness storage with stable IDs. Global skills support create, edit,
  delete, duplicate, `SKILL.md` import, and fork-to-project; project skills can be edited,
  deleted, imported, and enabled, but not forked. Repo skills under `.g-harness` are discovered
  read-only. Active skills reach the system prompt with the absolute path of their `SKILL.md`, so
  the agent reads the full text on demand.
- **MCP servers** — an owned SQLite catalog with manual JSON import, real stdio and HTTP
  servers, health checks, enable/disable, and per-session selection. No on-disk discovery.
  A server can use `exposure: "codemode"` so its tool schemas stay out of the prompt and are
  reached from JavaScript batches instead.
- **Experimental codemode** — off by default. When enabled, pi's built-in QuickJS sandbox runs
  one JavaScript script that batches reads and MCP calls with `Promise.all` and returns only the
  summary. Settings > Built-in tools marks it `Experimental`; project overrides can enable it
  per project. Nested `tools.*` calls still pass through the permission extension and the path
  sandbox.
- **Interface scale** — 85–135% in 5% steps, persisted in SQLite and bound to
  `Ctrl+=` / `Ctrl+-` / `Ctrl+0`.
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

## Hermetic by construction

G Harness owns all customization state. For that state it reads only its configuration directory
(the platform app-data directory listed below) and the `.g-harness` folder of each attached
project, plus a `SKILL.md` the user explicitly selects for import:

- `<config_dir>/skills/<slug>/SKILL.md` — global skills
- `<config_dir>/prompts/*.md` — global slash prompts
- `<config_dir>/projects/<project_id>/skills/<slug>/SKILL.md` — project skills
- `<config_dir>/projects/<project_id>/prompts/*.md` — project slash prompts
- `<project_folder>/.g-harness/skills/<slug>/SKILL.md` — repo skills, read-only
- `<project_folder>/.g-harness/prompts/*.md` — repo prompts, read-only
- `<project_folder>/.g-harness/rules/*.md` — repo rule files

It never reads `~/.pi`, project `.pi/` directories, `AGENTS.md` / `CLAUDE.md`, or another
harness's configuration. There is no import-on-start and no fallback path: the owned store is the
only source. Pooled, warm-spare, and `/btw` children are pinned to a private runtime agent
directory through both `PI_CODING_AGENT_DIR` and `--agent-dir`; the `--version` probe gets
`PI_CODING_AGENT_DIR` but no `--agent-dir`. `pi` session files live under `--session-dir`.

Skills have stable IDs: `global:<slug>`, `project:<project_id>:<slug>`, and
`repo:<canonical_path>`. Settings > Skills manages global skills (create, edit, delete, duplicate,
import a `SKILL.md`, default-enabled switch). Project settings manage project skills, fork a
global skill into a project, import a `SKILL.md`, and enable or disable global, project, and repo
skills for that project. Repo skills are read-only, new projects start from the globally enabled
set, and active skills reach the system prompt as metadata with the absolute path of their
`SKILL.md`.

Global rules are edited in Settings > Rules. Project settings edit project rules, choose whether
to inherit the global rules, and enable or disable individual `.g-harness/rules` files.

`/learn [focus]` is a builtin in the slash menu. It builds a compact inventory of the current
global/project rules and the enabled skill/prompt metadata, asks the model for a review and a
strict `learning-proposal`, and applies only validated items (`global_rule`, `project_rule`,
`global_skill`, `project_skill`, `global_prompt`, `project_prompt`) into the stores listed above.
The apply command writes an audit event, returns a per-item report, and the next turn picks up a
new configuration revision automatically. Foreign paths (`~/.pi`, `.pi/`, `AGENTS.md`,
`CLAUDE.md`) are rejected by the validator.

Each project profile can set a default connection, model, thinking level, and execution mode.
An empty field means "same as global"; a new chat uses an explicit choice first, then the project
default, then the global default. Built-in tool overrides apply after the global policy; unknown
stored keys are preserved but ignored.

The MCP catalog is owned SQLite state. Settings > MCP imports pasted JSON: servers are appended
with fresh `mcp-<uuid>` IDs, are enabled, and are not assigned to projects or chats
automatically; existing rows are never replaced. There is no on-disk MCP discovery. Each server
has an `exposure` setting: `direct` (default) declares its tools to the model, while `codemode`
keeps them callable from codemode scripts only. While the session's codemode switch is off, a
`codemode` server is written to `mcp.json` as `direct`; G Harness never hides a selected server.

The interface scale is 85–135% in 5% steps and is persisted in SQLite. Settings > Appearance
offers presets and −/+ controls; `Ctrl+=` / `Ctrl++` zoom in, `Ctrl+-` zooms out, and `Ctrl+0`
resets to 100%. Scale is not model-visible, so it never restarts `pi`.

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
npm test
npm run build
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
cd ..
npm run verify:harness
cargo build --release --features tauri/custom-protocol --manifest-path src-tauri/Cargo.toml
npm run verify:gui
```

`verify:harness` runs thirteen live scenarios against the installed `pi`, the real permission
extension, the real `g-harness --mcp-memory` server, and a loopback OpenAI-compatible SSE
server: full system prompt, memory MCP, sandbox containment, readonly/smart/auto, thinking
levels, multi-turn reuse with intermediate text, a late-turn attachment on the same live
process, hermetic isolation, the `/learn` round-trip, and four codemode scenarios (default-off,
parallel reads in one model step, sandbox-escape denial in smart and auto, and
readonly/smart/manual approvals). A missing `pi` or binary is a hard failure, never a skip.

`verify:gui` launches the release `g-harness.exe`, connects to its WebView2 through CDP, and
drives the real UI: model connection, project + folder, a write approval, the real file, `/learn`,
“Применить изменения”, the refreshed project settings, and the next live request carrying the
new rule and skill. Both commands use only loopback mock models.

## How it works

G Harness keeps one `pi` process per chat in RPC mode and reuses it across turns. The first prompt
starts the process; later prompts reuse it while the model, thinking level, execution mode, MCP
servers, rules, goal, skills, prompt templates, built-in tool policy, and project folders stay
unchanged. Idle processes are evicted after `PI_POOL_IDLE_SECS` (900 seconds by default), and a
configuration change or chat deletion replaces the process on the next turn without losing
history.

The app also works when launched from a desktop shortcut, where it inherits none of the
terminal's environment: the login-shell `PATH` is probed once and cached, the proxy settings are
recomputed for each spawn, and both are applied to every `pi` process. So `pi`, `node`, `npx`,
and `uvx` resolve and loopback traffic always bypasses the proxy. `PI_BIN` can pin a specific
`pi` binary; if the binary is missing or does not start, the status line says which of the three
reasons applies.

Each chat has an isolated agent directory holding the generated `models.json`, the MCP config,
copied prompt templates, the permission extension, and the session system prompt. The directory is
forced on the child through both `PI_CODING_AGENT_DIR` and `--agent-dir`, so an inherited value
cannot leak another harness's configuration. `models.json` stores the `$PI_LLM_API_KEY`
environment reference (pi interpolates `$NAME`); the key itself is passed only in the child
environment plus the protocol variable (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, or
`GEMINI_API_KEY`).

`pi` runs with its working directory set to the project folder (or the session workspace when
no folder is attached). The `--tools` gate follows the execution mode: `readonly` grants only
`read,grep,find,ls`, while `manual`, `smart`, and `auto` grant read, `edit`, `write`, and `bash`
plus `mcp__*`. When the effective built-in policy enables `codemode`, the bridge adds
`codemode` to `--tools` and loads `-e builtin:codemode`; when it is off, neither appears. The
generated permission extension is the second line of defense: it enforces the canonical path
allowlists in all four modes and asks for confirmation in `manual`/`smart`. pi 1.8.0 routes
every nested `tools.*` call from a codemode script back through the same `tool_call` pipeline,
so the sandbox and mode checks apply to each inner call. `manual` shows the JS script before
running it; `smart`, `readonly`, and `auto` do not double-confirm codemode itself.
An optional warm spare (`pi_warm_spare=1`, off by default) keeps
one extra configured process ready for the newest working directory. The full RPC contract is
documented in [`docs/pi-rpc.md`](docs/pi-rpc.md).

Set `G_HARNESS_CONFIG_DIR` to a non-empty absolute path to run the app against an isolated
configuration directory (used by the GUI E2E; the user's real database is never touched).

Local data lives in the platform app-data directory (`<config_dir>`):

- Windows: `%APPDATA%\io.github.hryzleff.gharness\`
- macOS: `~/Library/Application Support/io.github.hryzleff.gharness/`

The database file is `g-harness.db`. Global skills and prompts live in `skills/` and `prompts/`;
per-project stores live in `projects/<project_id>/`; `runtime/pi/<chat_id>/` holds the per-chat
agent directory and `pi` session files.

## License

MIT — see [LICENSE](LICENSE).
