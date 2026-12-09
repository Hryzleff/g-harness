# `pi` RPC integration

`pi_bridge.rs` runs [`pi-coding-agent`](https://github.com/earendil-works/pi) in its official
RPC mode (`--mode rpc`) and forwards its JSONL events to the frontend. A chat keeps one process
warm across turns instead of starting `pi` per prompt; the contract follows the
[upstream RPC documentation](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/rpc.md).

## Binary discovery

A GUI launched from the OS shortcut does not inherit the terminal's environment, so `pi` is
looked up in a fixed order, and the result is cached for the lifetime of the process
(`pi_bridge::binary_path`):

1. **`PI_BIN`** — absolute path to the executable. It is authoritative: when it is set, the app
   uses that file or reports it as missing. A `PI_BIN` that does not point at a file (a typo, a
   directory, a dangling symlink) is never papered over by a `PATH` hit the user did not ask
   for. The check is `is_file`, not `exists`, so a directory is rejected immediately.
   An empty or whitespace-only value counts as unset.
2. **Merged spawn `PATH`.** macOS/Linux run `$SHELL -ilc` with a 4 s timeout and take the
   `PATH` from the marker-delimited dump (with a hard denylist for `HOME`, `PWD`, `SHELL`,
   and the prompt/rc hooks). That `PATH` is merged with the inherited `PATH`: inherited
   entries stay first, probe-only entries are appended, duplicates are dropped. Windows has
   no portable login-shell probe: the inherited `PATH` is widened with the directories that
   exist on the host (`~/.cargo/bin`, `~/.bun/bin`, `~/.volta/bin`, `~/.local/bin`,
   `%APPDATA%\npm`, `%LOCALAPPDATA%\Microsoft\WinGet\Links`, `%LOCALAPPDATA%\pnpm`,
   `%LOCALAPPDATA%\Programs\nodejs`, `%ProgramFiles%\nodejs`, …). `pi` is looked up on this
   merged `PATH`.
3. **Inherited `PATH`** — the raw environment the app itself was started with, used as the
   final lookup.

`PATHEXT` is honored on Windows, so an npm shim (`pi.cmd`) resolves like a native `pi.exe`.
Entries are split only on the platform separator, so directories with spaces or unicode are
not broken by the merge.

## Spawn environment

Every `pi` the app starts — pooled chat processes, warm spares, and the one-shot `/btw`
question — receives the same overlay from `proxy_env::child_env()` plus one merged `PATH`
(`pi_bridge::apply_spawn_env`). It is an overlay (`env`, never `env_clear`), so `pi` still
inherits the rest of the app's environment, and `PATH` appears exactly once.

- **Proxy.** `HTTPS_PROXY`, `HTTP_PROXY`, and `ALL_PROXY` are copied in both spellings
  (lowercase is emitted alongside the uppercase name, because tools disagree on which they
  read). A value is taken from the login-shell environment when the shell has it — a shortcut
  launch sees none of the terminal's variables — and from the app's own environment
  otherwise. An empty value counts as absent, so it never blanks an inherited proxy.
- **`PI_CODING_AGENT_DIR`.** Pooled turns, warm spares, and `/btw` are pinned to a G Harness
  agent directory inside `<runtime>/pi/`: the chat's own `<agent-dir>` for turns, and a prepared
  `<agent-dir>` for `/btw`. It is set after the environment overlay, so a value inherited from the
  user cannot win. The same path is passed as `--agent-dir`, and the child reads its pi
  configuration (`models.json`, `mcp.json`, `prompts/`, `harness-permissions.ts`) only from
  there. Session files are separate and live under
  `--session-dir <runtime>/pi/<chat-id>/sessions` (or the `--session <path>` file when
  reattaching). The `--version` probe is not a session process: it receives
  `PI_CODING_AGENT_DIR=<runtime>/pi/probe/agent` but no `--agent-dir` and no session flags.
- **`NO_PROXY`.** Always emitted, in both spellings, and always contains `localhost`,
  `127.0.0.1`, and `::1` in addition to whatever was inherited. The loopback model gateway is
  therefore never routed through the proxy — a proxied `127.0.0.1` fails in ways that look
  like a dead model.
- **`PATH`.** One value: the login-shell snapshot (which already merges the inherited `PATH`)
  merged once more with the inherited `PATH`, so inherited entries stay first and any
  shell-only or fallback directory is appended once.
- **stdio MCP servers.** They are children of `pi` and inherit its process environment, so the
  proxy variables, `NO_PROXY`, and `PATH` reach them without a second overlay. The MCP
  healthcheck resolves stdio commands with `mcp_registry::find_in_path`, which uses the same
  `PATH` a spawned `pi` sees, so a server `pi` can start is never reported missing.

## Runtime mode and status

The runtime mode is derived from the environment:

| Condition | Mode |
|---|---|
| `pi` is not found | `blocked` — explicit error |
| The connection has no API key for a remote URL | `blocked` — explicit error |
| The local endpoint is unreachable | `blocked` — explicit error |
| `pi` found, key present, endpoint reachable | `rpc` |

There is no mock streamer and no hidden fallback: every configuration error is returned to the
UI and stops the operation before `pi` starts.

When `mode` is `blocked` because of the binary, `PiStatus.detail` names the exact reason
(`pi_bridge::missing_pi_detail`):

| Situation | `detail` |
|---|---|
| `PI_BIN` is set but is not a file | `PI_BIN указывает на несуществующий файл: <PI_BIN>` |
| No `pi` on the login-shell `PATH` or the inherited `PATH` | `pi не найден ни в PATH login-shell, ни в системном PATH` |
| `pi` resolved, but `--version` fails | `pi найден, но не запускается: <stderr, exit code, or spawn error>` |

In the third case the binary path is still reported and `installed` stays `true`, because the
failure is the binary's own message, not a missing install. The `--version` probe runs with the
same environment an RPC child gets, so it fails for the same reasons a turn would.

## Process arguments

```text
pi --mode rpc
   ( --session <path>                                       # existing chat: reattach
   | --session-id <chat-id> --session-dir <runtime>/pi/<chat-id>/sessions )
                                                            # fresh chat: create
   --no-builtin-tools
   --thinking <off|minimal|low|medium|high|xhigh>
   --tools read,grep,find,ls[,edit,write,bash][,codemode],mcp__*
   --no-extensions
   -e <agent-dir>/harness-permissions.ts                    # pooled turns only
   [ -e builtin:codemode ]                                  # only with the opt-in switch
   [ -e builtin:mcp | --no-mcp ]                            # servers in mcp.json or not
   --no-skills
   --no-prompt-templates
   [--prompt-template <agent-dir>/prompts]                  # when prompts were copied
   --no-context-files
   --no-approve
   --agent-dir <agent-dir>
   --provider <provider>
   --model <model-id>
   --system-prompt <agent-dir>/system-<chat-id>.md
```

Notes:

- Exactly one of the two session forms is passed. `--session <path>` reattaches to the file
  stored in `sessions.pi_session_path`; `--session-id <chat-id> --session-dir <dir>` creates a
  session for a chat that has no history yet. The file `pi` reports from `get_state` is what the
  app stores, so a later cold start can reattach to it.
- `--no-session` is valid only for the one-shot `/btw` side question. A chat process is never
  started with it.
- `--no-builtin-tools` leaves the built-in tool choice to `--tools`. `readonly` passes
  `read,grep,find,ls`; `manual`, `smart`, and `auto` pass `read,grep,find,ls,edit,write,bash`.
  The explicit `mcp__*` pattern keeps MCP tools declared (pi otherwise filters them when a
  `--tools` allowlist is present). `/btw` always uses the read-only set and never loads MCP.
- `--no-extensions` removes discovery and every other builtin. The permission extension is
  always explicit. pi 1.8.0 implements its MCP client as `builtin:mcp`: when the owned
  `mcp.json` contains at least one server (including `harness-memory`), the bridge adds
  `-e builtin:mcp`; otherwise it adds `--no-mcp`. `.g-harness` MCP config is never read.
- `codemode` is also a builtin extension. `--tools` only activates it; it does not load it
  while `--no-extensions` is in force. The bridge therefore adds both `codemode` to `--tools`
  and `-e builtin:codemode` when the effective built-in policy enables it. When the switch is
  off, neither the tool nor the extension is loaded and the system prompt has no codemode
  section.
- `--no-context-files` prevents `pi` from reading `AGENTS.md` or `CLAUDE.md` on its own. The
  harness never reads them either; the composed system prompt file is the only context source.
- `--agent-dir` isolates per-session configuration: `models.json`, `mcp.json`, `prompts/`,
  `harness-permissions.ts`, and `system-<session>.md`. The same path is forced through
  `PI_CODING_AGENT_DIR`, so an inherited user value cannot redirect the process.
- `--no-skills` means `pi` never scans for skills. Enabled skills are listed in the composed
  system prompt as metadata with the absolute path of their `SKILL.md`; the agent reads the file
  on demand with its `read` tool.
- `--prompt-template <agent-dir>/prompts` enables only the prompt files copied from G Harness
  storage; `--no-prompt-templates` disables everything else. The flag is omitted when no prompt
  was copied. `/learn` is a builtin in `slash.rs`, not a copied file.
- `--thinking` receives the native `pi` level selected in the composer. `models.json` declares
  `reasoning: true`, `contextWindow`, and `maxTokens`, so pi's `clampThinkingLevel` keeps
  `low`/`medium`/`high` instead of collapsing them to `off`.
- `--system-prompt` always receives the **file path** `<agent-dir>/system-<chat-id>.md`, never
  the multiline text. pi 1.8.0 resolves an existing path by reading the file; this keeps the
  prompt out of Windows `cmd.exe`, which would split a raw multiline argv at the first `\n`.
  Every dynamic argv value is also rejected if it contains CR/LF/NUL or a cmd metacharacter.
- The `/goal` text is the top layer of `system-<session>.md`, followed by the base prompt and
  the project context.
- The process working directory is the project folder when one exists, otherwise the isolated
  session workspace.
- The process is long-lived. It serves every turn of its chat until the configuration changes,
  the chat is deleted, it goes idle, or the app exits. `agent_settled` ends a *turn*, not the
  process.

## Execution modes and path sandbox

`EXECUTION_MODES` is `readonly`, `manual`, `smart`, and `auto`. The mode is stored per project and
per session; changing it is part of `ConfigRevision`, so the next turn respawns pi with the new
`--tools`.

| Mode | pi `--tools` | Permission extension |
| --- | --- | --- |
| `readonly` | `read,grep,find,ls` | read-only built-ins and memory auto; external MCP confirms; `edit`/`write`/`bash` hard-blocked |
| `manual` | full set | every tool call confirms |
| `smart` (default) | full set | read-only built-ins and memory auto; `edit`/`write`/`bash` and external MCP confirm |
| `auto` | full set | no dialogs; the path sandbox still applies |

When the effective built-in policy enables `codemode`, `codemode` is appended to every mode's
`--tools` list. The tool gate stays mode-aware: `readonly` still omits `edit`/`write`/`bash`, so
a script cannot call them; `smart` and `manual` still confirm the nested write/edit/bash/MCP
calls individually. See [Experimental codemode](#experimental-codemode).

The Rust bridge writes `<agent-dir>/sandbox.json` atomically before every turn and passes its
path as `PI_HARNESS_SANDBOX_FILE`. The permission extension re-reads that document on every
`tool_call`, so a file attached on a later turn is allowed without respawning a live pi process.
The document contains:

- `writeRoots` — canonical attached project folders plus `<runtime>/pi/<chat>/workspace`.
- `readRoots` — every write root plus the directories of all discovered `SKILL.md` files.
- `allowedFiles` — attachments of the current turn that live outside the roots.
- `denyRoots` — `<chat>/agent`, `<chat>/sessions`, `<config>/g-harness.db`, and its `-wal`/`-shm`
  sidecars.

`harness-permissions.ts` resolves each `read`, `grep`, `find`, `ls`, `write`, and `edit` target
relative to the process cwd, runs it through `realpathSync` (for a new file: the nearest existing
parent plus the tail), normalizes `\\?\`, separators, and Windows case, and checks the deny roots
before the allowlists. A target outside the lists returns `{ block: true, reason }`; it never
silently falls back. `read` also accepts the exact `allowedFiles`. Bash runs with the
project/workspace cwd, asks with the full command in `manual`/`smart`, and rejects obvious shell
escapes (parent traversal, drive/UNC absolute paths, home variables) in every mode. URL schemes
such as `http://` and `https://` are not treated as drive paths.

## Experimental codemode

`codemode` is pi 1.8.0's opt-in QuickJS tool. One model-issued script can call the session's
other tools through `tools.<name>(args)`, run calls in parallel with `Promise.all`, and return
only the aggregated text. The sandbox itself has no Node APIs, filesystem, network, or timers.
G Harness exposes it as a normal built-in switch:

- **Off by default.** `builtin_tool:codemode` is absent until the user enables it in
  Settings > Built-in tools or overrides it per project. With the switch off, `codemode` is not
  in `--tools`, the extension is not loaded, and the generated system prompt has no codemode
  text.
- **On.** `tools_for_mode` appends `codemode`, `apply_extension_args` adds
  `-e builtin:codemode`, and the system prompt gains a short rule to batch independent reads
  and MCP calls and return only the extract. The tool is still subject to the normal
  `ConfigRevision`: enabling or disabling it respawns the live process on the next turn.
- **UI.** The switch is marked `Experimental` in both the global and project settings. Its
  description is Russian because it is a user-facing opt-in.

Security contract for nested calls (verified against the installed 1.8.0 sources):

- pi routes every `tools.*` call through the agent's real tool pipeline
  (`core/nested-tool-calls.js`, `AgentSession._executeNestedToolCall`). The `tool_call`
  extension hook fires with the raw `toolName` (`read`, `write`, `bash`, `mcp__...`) and
  `parentToolCallId` set to the codemode call.
- Therefore `harness-permissions.ts` checks each nested target with the same canonical path
  sandbox, deny roots, and mode rules as a direct call:
  - `readonly` removes `edit`/`write`/`bash` from `--tools` and the extension hard-blocks them
    if reached;
  - `smart` confirms nested `write`/`edit`/`bash` and external MCP calls; read-only tools and
    memory run automatically;
  - `auto` keeps the path sandbox but skips dialogs; `manual` confirms every nested call.
- The codemode call itself is confirmed only in `manual`, with the JavaScript source (not a
  JSON one-liner) in the dialog. `smart`, `readonly`, and `auto` do not add a second approval
  on top of the per-nested-call checks. A script cannot reach a path or a mode action that a
  direct call could not reach.
- The codemode result goes through the same `normalize_tool_result`/`mask_tool_result` path as
  a direct result, so the SQLite record and UI event obey the project masking policy. The live
  batching scenario writes a fake credential into a readable file and asserts the stored
  codemode result contains `••••••`, not the raw value.

MCP exposure interacts with the switch. A server may set `exposure: "codemode"` to keep large
tool schemas out of the prompt. When codemode is off, `build_pi_mcp_config` writes that server
as `exposure: "direct"` instead of dropping it: pi auto-activates codemode for codemode-exposed
servers, but the extension was deliberately not loaded, so keeping `codemode` would leave the
server selected yet unreachable. Direct is the one contract with no invisible servers.

The live gate covers the four invariants: default-off absence, real parallel batching in one
model step, sandbox denial (including `auto` and an `../agent` write attempt), and
readonly/smart/manual approval behaviour.

## Live harness gate

`npm run verify:harness` runs `src-tauri/tests/harness_e2e.rs`. The suite starts a deterministic
OpenAI-compatible SSE server on `127.0.0.1:0`, records every request, and uses a headless Tauri app
plus the real `PiBridge`, SQLite, permission extension, installed `pi`, and
`g-harness --mcp-memory`. It asserts thirteen scenarios: full system prompt in `session.jsonl`
and in the raw HTTP request, live `harness-memory`, sandbox containment, all four execution
modes, `thinkingLevel` `high`/`off`, multi-turn process reuse with intermediate text in SQLite,
an attachment added on a later turn being readable without respawn, the hermetic `HOME`/`.pi`
canary, `/learn` apply followed by the next live request, and four codemode scenarios:
default-off, parallel reads in one step, sandbox escape denial in `smart` and `auto`, and
readonly/smart/manual approvals. A missing `pi` or `g-harness` binary is a hard failure, never
a skip.

`G_HARNESS_MEMORY_BIN` is a test hook: when set, it must name the real `g-harness` binary used by
the memory MCP config. Production leaves it unset and uses `current_exe`.

`npm run verify:gui` drives the release `g-harness.exe` through WebView2 CDP. It isolates
`G_HARNESS_CONFIG_DIR` and `WEBVIEW2_USER_DATA_FOLDER`, launches the window with
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>`, and runs the real UI:
model connection, project + folder, a write approval, the physical file, `/learn`, the apply
button, the refreshed project settings, and the next live request. The script kills the process
tree in `finally` and removes its temporary directory.

`PI_RPC_ARGS` is **refused**: the pooled contract owns the session flags (`--session-id` +
`--session-dir`, or `--session`) and the agent dir. A replacement argument list cannot supply
them, so the chat would start without a session file. Set `PI_BIN` instead to run a different
`pi` binary. `PI_MODEL_ID`, `PI_MODEL_ENDPOINT`, and `PI_MODEL_API` are also passed in the
environment.

## Process lifetime

- **Deferred start.** Nothing is spawned until a chat sends its first `prompt` (or `/compact`).
  A chat that is only opened costs no process.
- **One process per chat.** `PiPool` keys live processes by chat id. A chat reuses its process
  while the configuration fingerprint (`ConfigRevision`) and the process itself are unchanged.
- **Idle timeout.** The reaper sweeps every 60 seconds and evicts processes idle for at least
  `PI_POOL_IDLE_SECS`, which defaults to `900` seconds. An unparsable or zero value falls back to
  the default; a busy process is never evicted.
- **`warmSpare`.** Opt-in, OFF by default: it is enabled only when the `pi_warm_spare` app
  setting is exactly `1` or `true`, which the settings panel exposes as a switch under
  «Рантайм и пути».
  After a turn settles, the app may start one spare process for that chat's **project working
  directory** and revision. A chat without a project runs in a private fallback workspace and
  never warms a spare, because no other chat could adopt a process keyed to it. A new chat that
  asks for the same `(working_dir, ConfigRevision)` key adopts the spare (`switch_session` when
  the chat already has a session file, otherwise the spare's empty session) instead of paying a
  cold start. The key covers every spawn-time input: model connection, model, thinking level,
  execution mode, MCP config, rules, goal, skills, prompts, built-in tool policy, and project
  folders.
  There is at most one spare for the whole app in this slice (per-`working_dir` keying is
  deferred): a spare that does not match a chat is killed, never silently reused, and the
  chat starts normally.
- **Revision change.** `pi` only applies `--system-prompt`, `--tools`, `--thinking`, `--model`
  and `--agent-dir` at spawn, so a changed revision replaces the process lazily on the next
  `prompt`/`compact`. A drain emits `context_restarted { reason }` before the process dies, so
  the UI never shows a silent restart. If a turn is still streaming when the process is
  replaced, its assistant row is closed as `error` with an explicit reason before the kill —
  the UI is never left on a stream that cannot finish.
- **Unload.** Deleting a chat, changing the model, a revision restart, the idle sweep, and app
  exit all end the process. On app exit `lib.rs` calls `PiPool::drop_all()` from the
  `RunEvent::Exit` hook, so every tracked child is killed before the process exits; `Drop for
  PiRuntime` plus `kill_on_drop(true)` cover the remaining teardown paths.

## ConfigRevision and context restarts

`ConfigRevision` is a deterministic digest of every spawn-time input that changes what the model
sees or how the process is configured:

- model connection, provider, base URL, protocol, key fingerprint, and model id;
- thinking level, execution mode, and chat goal;
- project folders, in order;
- the effective built-in tool ids after the global policy and project overrides;
- the generated `mcp.json`;
- the composed rules/context text, including project rules, inherited global rules, the explicit
  inheritance marker, and the enabled `.g-harness/rules` file states;
- enabled skills as `name|absolute path|mtime` per `SKILL.md`;
- copied prompts as `file name|absolute source path|mtime`.

`ui_scale` is deliberately excluded: it is not model-visible and never restarts `pi`.

The context-restart commands — skill CRUD, duplicate, import or fork, prompt CRUD, global or
project rules, rule-file toggle or inheritance, built-in tool override, MCP catalog or per-chat
MCP change, thinking or execution mode, session goal, model switch, model-connection save or
delete, project folders, and moving a chat between projects — close any in-flight turn, drop the
affected live process, and emit `context_restarted { reason }` immediately. A model-connection
save or delete restarts every live chat bound to that connection; an unreadable session list
restarts every live chat rather than leaving stale warm context. The next prompt spawns cold
against the new revision; the UI never sees a silent restart. A revision mismatch detected at
spawn time emits the same event before the replacement process starts.

## models.json

For every session, `<agent-dir>/models.json` is generated from the active `ModelConnection` in
SQLite. `apiKey` holds an *environment reference*, not the key: `pi` interpolates `$NAME` and
`${NAME}` from the child environment (`dist/core/resolve-config-value.js`) and treats every other
value as a literal. The reference is `"$PI_LLM_API_KEY"`; the secret itself never lands on disk.

```json
{
  "$schema": "https://pi.dev/schemas/models.schema.json",
  "providers": {
    "openai_model_cloud_openai": {
      "baseUrl": "https://api.openai.com/v1",
      "api": "openai-responses",
      "apiKey": "$PI_LLM_API_KEY",
      "models": [
        {
          "id": "gpt-4.1-mini",
          "name": "OpenAI",
          "api": "openai-responses",
          "input": ["text", "image"]
        }
      ]
    }
  }
}
```

The key is also exposed through the protocol environment variable (`OPENAI_API_KEY`,
`ANTHROPIC_API_KEY`, or `GEMINI_API_KEY`). A local connection without a key uses the placeholder
`ollama` in both places. A remote URL without a key never starts.

The `api` value at provider and model level matches the connection protocol:
`openai-completions`, `openai-responses`, `anthropic-messages`, or `google-generative-ai`.

The model entry always advertises `"input": ["text", "image"]`. A provider that cannot accept
images surfaces its own explicit error — the harness never silently strips the attachment.

## mcp.json

The MCP catalog is owned SQLite state: `mcp_configs` rows whose `category` is `managed`. G Harness
does not read MCP configs from disk and does not import anything on startup. Servers enter the
catalog through the UI or through Settings > MCP, which pastes JSON into `import_mcp_json`
(accepting an `mcpServers` or `servers` object). Import appends rows only: every server gets a
fresh `mcp-<uuid>` id, starts enabled and managed, and is not assigned to a project or chat
automatically; existing rows are never replaced. Malformed JSON or a missing server map fails
with an explicit error; an entry with neither `url` nor `command` fails naming the offending
server key.

For each chat, only the enabled servers selected for that chat are written to
`<agent-dir>/mcp.json`. The stored per-chat selection is authoritative: an explicit empty
selection means no MCP servers, even when the chat belongs to a project with MCP defaults.
Project MCP defaults apply only at chat creation, when the initial selection is empty (or when
the caller names those servers explicitly in that initial selection); after creation, changing
the selection replaces the stored list. The built-in `harness-memory` server is the same binary
running with `--mcp-memory` and provides the `search_sessions` tool. `${...}` placeholders in the
MCP config are expanded from the `pi` process environment.

```json
{
  "$schema": "https://pi.dev/schemas/mcp.schema.json",
  "mcpServers": {
    "harness-memory": {
      "command": "/path/to/g-harness",
      "args": ["--mcp-memory"],
      "env": { "G_HARNESS_DB": "/path/to/g-harness.db" },
      "exposure": "direct"
    },
    "my-mcp": {
      "command": "npx",
      "args": ["-y", "my-mcp-server"],
      "env": { "TOKEN": "${MY_MCP_TOKEN}" },
      "exposure": "direct"
    },
    "heavy-db": {
      "command": "node",
      "args": ["heavy-db-mcp.js"],
      "exposure": "codemode"
    }
  }
}
```

- `exposure` is `direct` by default: the server's tools are declared to the model. A server may
  instead store `codemode`, which keeps its schemas out of the prompt and makes its tools
  callable only from codemode scripts.
- While the session's codemode switch is off, a `codemode` server is written as `direct`.
  G Harness never emits a config whose tools are unreachable: the invariant is “selected server
  is visible”, not “exposure is silently preserved”.
- `${ENV}` placeholders in `headers` and `env` are expanded from the `pi` process environment;
  the values themselves are never written to `mcp.json`.

## Skills and prompt templates

Skill discovery reads only G Harness storage. A directory counts only when it contains
`SKILL.md`:

- `<config_dir>/skills/<slug>/SKILL.md` — global;
- `<config_dir>/projects/<project_id>/skills/<slug>/SKILL.md` — project;
- `<project_folder>/.g-harness/skills/<slug>/SKILL.md` — repo, read-only.

IDs are stable: `global:<slug>`, `project:<project_id>:<slug>`, and `repo:<canonical_path>`
(forward slashes). `pi` is started with `--no-skills`, so it never scans a skills directory
itself. The composed system prompt lists every active skill as one metadata line — name,
description, and the absolute path of its `SKILL.md` — so the agent reads the full text with its
`read` tool only when the description matches. Repo skills are read-only in the UI. Global skills
support create, edit, delete, duplicate, `SKILL.md` import, and fork-to-project; project skills
support edit, delete, and `SKILL.md` import, but cannot be forked.
`/skill:<slug>` resolution for a project tries enabled project-store skills first, then repo
skills, then global skills; a chat without a project resolves only global skills.

Prompt templates follow the same ownership rule. The harness rebuilds `<agent-dir>/prompts/`
from the global store, the project store, and each attached folder's `.g-harness/prompts`, then
passes that directory with `--prompt-template`; `--no-prompt-templates` disables pi's own
templates. Global prompts win over project prompts when file names collide. Repo prompts are
read-only. The `prompts_fingerprint` records each copied file's name, absolute source path, and
modification time, so editing a prompt changes `ConfigRevision` and restarts the affected chats.

## stdin: commands

One JSON line per command:

```json
{"id":"prompt-1","type":"prompt","message":"Review the open tasks…"}
```

Abort the current turn (the process stays alive):

```json
{"type":"abort"}
```

Compact the live session (the bridge awaits the reply for up to 180 s and
persists its `firstKeptEntryId`; pi reports no compaction epoch, and
`success:false` is an error):

```json
{"id":"compact-2","type":"compact"}
```

Point a live process (including a warm spare) at another session file:

```json
{"type":"switch_session","sessionPath":"/path/to/session.jsonl"}
```

The stdin stream stays open for the whole life of the process. Closing it (EOF) is the normal
shutdown signal; it is not closed after each turn.

## stdout: events

RPC returns `response` replies for commands and a stream of session events. The bridge handles:

| Event | Bridge behavior |
|---|---|
| `response` (`command: prompt`) | `success:false` → `error` and turn end; `disposition: handled` ends the turn immediately |
| `message_update.assistantMessageEvent.text_delta` | `text_delta` to the frontend |
| `message_update.assistantMessageEvent.thinking_delta` | `thinking_delta` |
| `message_update.assistantMessageEvent.error` | `error` |
| `tool_execution_start` | creates a `ToolCall`, stores it in SQLite, emits `tool_call_start` |
| `tool_execution_update` | `partialResult` → `tool_execution_update` (progress only; the event the batcher may drop) |
| `tool_execution_end` | result → `tool_call_result`, stores it in SQLite |
| `message_end` | authoritative assistant text/thinking replaces the deltas; usage is recorded |
| `agent_settled` | closes the turn: final stats, `pi_leaf_id`, assistant row, `done`; the process stays warm |

`response` lines are correlated by `id`: one reader owns stdout and resolves the waiting request
(`get_state`, `get_entries`, `get_session_stats`, `abort`, `switch_session`, …). A response with
no waiter is ignored, not fatal.

MCP tool names arrive as `mcp__<server>__<tool>`; the server is matched against the active
catalog by normalized id (`my-mcp` → `my_mcp`).

Tool results are normalized to `ToolResult`:

- `result.details` / `structuredContent` with `columns` and `rows` → `kind: "table"`;
- a JSON array of objects in text `content` → table;
- otherwise `kind: "text"` (rendered as a monospace block).

Tabular SQL results therefore land in the data grid, while arbitrary MCP output becomes a text
block.

## Tauri events

Channel `pi://events`, one batch per 32 ms tick and one batch per terminal event:

```ts
{
  sessionId: string,
  events: Array<
    | { type: "text_delta"; delta: string }
    | { type: "thinking_delta"; delta: string }
    | { type: "tool_call_start"; toolCall: ToolCall }
    | { type: "tool_call_result"; toolCallId: string; result: ToolResult; status: string; durationMs: number }
    | { type: "tool_execution_update"; toolCallId: string; output: string }
    | { type: "error"; message: string }
    | { type: "context_restarted"; reason: string }
    | { type: "done"; messageId: string; stopped: boolean }
  >
}
```

`text_delta` and `thinking_delta` are queued and coalesced; every other event flushes the batch
immediately, so a turn never ends on a buffered tail. The queue is capped at 1000 events and the
only event dropped at the cap is `tool_execution_update` (tool progress, superseded by
`tool_call_result`). The frontend ignores `tool_execution_update` for now.

`send_prompt` returns `userMessage`, `assistantMessageId`, `session`, and `mode` (`rpc`) before
the first event. `done` finalizes one turn; the chat's process stays warm for the next one. A
missing key or a missing `pi` is an explicit error before launch.

## Cancellation and shutdown

`cancel_generation`:

1. sets the cancellation flag;
2. sends `{"type":"abort"}` to `pi` stdin;
3. waits for `agent_settled {aborted:true}` and emits `done {stopped:true}`;
4. leaves the process running and idle, ready for the next prompt. `abort` never kills `pi`.

On app exit the `RunEvent::Exit` hook calls `PiPool::drop_all()`: every tracked child is asked to
exit before the event loop returns, so no `pi` process outlives the app even if a reader task is
still alive. A revision change, chat deletion, or the idle sweep kills the process on purpose;
`Drop for PiRuntime` plus `kill_on_drop(true)` cover teardown paths that never reach the hook.

## History consistency

SQLite is the authority for the UI and the audit log; the `pi` session file is the authority for
the model context. The two are tied together by these columns:

- `sessions.pi_session_path` — the file `pi` reported from `get_state` when the chat's process
  was created or adopted.
- `sessions.pi_leaf_id` — the `leafId` reported by `get_entries` after every `agent_settled`.
- `sessions.first_kept_entry_id` — the `firstKeptEntryId` from the awaited `compact` response.
  pi exposes no compaction epoch, so the column is the whole compaction bookkeeping.

On a cold start the bridge verifies the binding *before* the first prompt:

1. `get_state.sessionFile` must equal `pi_session_path` (path comparison is platform-correct:
   separators and Windows letter case do not matter);
2. when `pi_leaf_id` is recorded, it must be the current `leafId` or a **real ancestor** when
   walking `parentId` from `leafId`. A leaf that advanced during the last aborted/errored turn is
   therefore still consistent; a leaf on a sibling or abandoned branch is rejected even though it
   still appears in `get_entries`.
   `messageCount` is never used: compaction lowers it.

A chat created before the stateful RPC switch, or one whose session file disappeared *after a
turn settled*, has history in SQLite but no `pi` session to attach to. It is a hard error, not an
empty context: «Сессия создана до перехода на stateful RPC или файл сессии отсутствует —
создайте новый чат; история доступна для чтения и через search_sessions». "Settled" means at
least one assistant row with `status = done` (`Db::has_settled_turn`). `pi` creates its session
file lazily, so a chat whose first turn died before any entry reached disk (SQLite has the user
row and an `error`/`streaming` assistant row, but no file) starts a fresh session and replaces
the stale path instead of being bricked.

Message text is never compared with SQLite. `pi` stores a transformed prompt (`/skill:`,
attachment metadata, local-analysis suffixes), and the app appends stderr to errored messages,
so text comparison would report drift on perfectly good history. Consistency is decided only by
the session file and the leaf chain.

## Project context, sandbox, and masking

Before starting `pi`, the harness assembles a layered system prompt:

1. the base G Harness prompt from `system.md`;
2. project rules from SQLite;
3. rule files under the attached folders' `.g-harness/rules/*.md` only; disabled files are
   omitted;
4. inherited global rules from `app_settings.global_rules_markdown` when the project inherits
   them; the inheritance state is explicit in the prompt;
5. active global, project, and repo skills — one line each: name, description, and the absolute
   path of the skill's `SKILL.md`, so the agent can read the full text with its `read` tool;
6. the catalog of active MCP servers for that chat (a `/btw` side question gets none);
7. sandbox limits.

A chat without a project uses the global profile: global rules plus globally enabled skills.

The harness reads no other harness's context. `AGENTS.md`, `CLAUDE.md`, and `.pi/rules` are
never read; `--no-context-files` additionally prevents `pi` from reading `AGENTS.md` or
`CLAUDE.md` on its own.

For a project with an existing folder, `pi` receives that folder as `current_dir`; otherwise it
uses the isolated session workspace. The tool gate follows the execution mode (see
“Execution modes and path sandbox”): `readonly` gets only `read`, `grep`, `find`, and `ls`, while
`manual`, `smart`, and `auto` also get `edit`, `write`, and `bash`; an enabled codemode switch
adds `codemode` to every mode. `--no-builtin-tools` keeps the base prompt from adding tools
outside `--tools`; `--no-extensions` disables third-party extensions (the harness loads only its
own `harness-permissions.ts` and, when needed, `builtin:mcp` and `builtin:codemode`),
`--no-skills` disables skill discovery, and `--no-context-files` keeps `pi` from
reading context files.

The built-in `local_tools` adapter parses CSV/TSV/JSON/SQL/MD from attachments and project
folders and returns a tabular `ToolResult` without external MCP. Prompts and tool results pass
through `masking.rs`: tokens, passwords, connection strings, emails, phones, and long personal
identifiers are replaced before they reach the model and the audit log.

Budgets: `Rules` and `Other Customizations` default to 20,000 tokens per project. When the
budget is exceeded, large rule files are replaced with path pointers and the UI shows a warning.
Skills enter the context as metadata only (name, description, and absolute `SKILL.md` path).

## Limitations

- Images (`png`, `jpg`/`jpeg`, `webp`, `gif`) are sent as native `prompt.images` blocks under the
  10 MiB limit; a missing, unreadable, or oversized image is an explicit error, never a silent drop.
  Other attachments reach the agent as metadata (name/path); the harness analyzes `csv`, `tsv`,
  `json`, `sql`, and `md` locally before the model call.
- The actual answer depends on the chosen LLM endpoint and MCP servers; without a key or `pi`
  the operation stops with an explicit error.
- `PI_RPC_ARGS` is refused: the pooled contract owns the session flags and the agent dir, so a
  replacement argument list would start a chat without a session file. Use `PI_BIN` to run a
  different `pi` binary.
- `read`, `grep`, `find`, `ls`, `write`, and `edit` are enforced by canonical path allowlists.
  `bash` runs with the sandbox cwd and rejects obvious escapes, but a shell is not an OS sandbox:
  a deliberately obfuscated command can still reach the host. Use `readonly` (no bash at the pi
  tool gate) for untrusted prompts that do not need shell execution.
- `warmSpare` keeps at most one extra process alive and only for a chat with a real project
  folder. It is an optimisation: while it is off, or for project-less chats, a new chat pays a
  normal cold start.
