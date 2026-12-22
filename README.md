<p align="center">
  <img src="docs/assets/icon.png" width="96" height="96" alt="G Harness" />
</p>

<h1 align="center">G Harness</h1>

<p align="center">
  A local-first desktop AI workspace with sandboxed tools, project context, and built-in sensitive-data masking.
</p>

<p align="center">
  <a href="https://github.com/Hryzleff/g-harness/releases">Download</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="#install">Install</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="#architecture">Architecture</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/shot-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/shot-light.png" />
    <img src="docs/assets/shot-light.png" width="100%" alt="G Harness desktop workspace" />
  </picture>
</p>

G Harness is a standalone desktop AI agent workbench built for teams and everyday work with local files and documents — no terminal, Node.js, or CLI configuration required. It combines a Rust/Tauri 2 backend, a React 19 UI, and a single local SQLite database.

## What it does

- **Projects & parallel chats** — organize folders, rules, skills, and default models per project. Run multiple chats in parallel without losing streams or pending approvals when switching tabs.
- **Sandboxed, approval-gated tools** — four execution modes (`readonly`, `manual`, `smart`, `auto`) control what the agent can read, edit, or run. Every file path is resolved via `realpath` against the active project sandbox, blocking symlink and parent-directory escapes.
- **Sensitive-data masking** — credentials, API keys, connection strings, emails, phone numbers, and personal identifiers are masked before reaching the model, UI, or local database (with optional local ONNX NER detection).
- **Bring your own model** — connect OpenAI, Anthropic, Google Gemini, OpenAI-compatible endpoints, or local models (Ollama / LM Studio). API keys stay in local storage and child-process environment variables.
- **Skills, MCP servers, and `/learn`** — attach reusable skills and managed MCP servers per project or chat, and use `/learn` to turn session corrections into durable rules and skills.
- **Native desktop experience** — built-in HTML/localhost preview drawer, drag-and-drop files and images, signed in-app updates, 7 interface languages (English, Russian, Simplified Chinese, French, German, Spanish — Spain & Latin America), light (Ink & Paper) and dark (Graphite & Bone) themes, and adjustable UI scaling.

## Install

### Windows

Download the installer from [Releases](https://github.com/Hryzleff/g-harness/releases) and run it. The agent runtime is bundled inside the installer; WebView2 is installed automatically if missing.

### macOS

Download the `.dmg` from [Releases](https://github.com/Hryzleff/g-harness/releases) (macOS 11.0+). The build is currently unsigned, so Gatekeeper will prompt on first launch: right-click the app and choose **Open**.

## Build from source

Requirements:
- Rust stable 1.92+ with Cargo
- Node.js 20.19+ or 22.12+
- Platform Tauri prerequisites (WebView2 on Windows, Xcode Command Line Tools on macOS)

```bash
git clone https://github.com/Hryzleff/g-harness.git
cd g-harness
npm install
npm run stage:pi
npm run tauri build
```

For local development:

```bash
npm run tauri dev
```

## Architecture

Under the hood, G Harness embeds the standalone [`pi`](https://github.com/earendil-works/pi) runtime as an internal agent engine over RPC (one pooled process per active chat, reused across turns while settings remain unchanged).

By design, G Harness is **hermetically isolated** from developer dotfiles: it reads only its own app-data directory (`%APPDATA%\io.github.hryzleff.gharness\` on Windows, `~/Library/Application Support/io.github.hryzleff.gharness/` on macOS, or `G_HARNESS_CONFIG_DIR`) and each project's `.g-harness/` folder — never `~/.pi`, `.pi/`, `AGENTS.md`, or `CLAUDE.md`. This ensures consistent sandbox boundaries and prevents accidental cross-tool leakage on shared or corporate machines.

Set `PI_BIN` only if you want to override the bundled engine binary during development.

### Development checks

```bash
npm run check
npm test
npm run build
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --lib --manifest-path src-tauri/Cargo.toml
npm run verify:harness
npm run verify:gui
```

- [`docs/pi-rpc.md`](docs/pi-rpc.md) — internal RPC protocol notes.

## License

MIT — see [LICENSE](LICENSE).
