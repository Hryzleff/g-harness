/**
 * Captures the README assets from the real release build.
 *
 * The binary embeds the built frontend, so a stale `g-harness.exe` would publish
 * screenshots of an old palette. Every capture therefore asserts the live CSS
 * tokens first and refuses to write files when they do not match Ink & Paper.
 *
 * Isolation: a throwaway config dir (G_HARNESS_CONFIG_DIR), a throwaway project
 * folder and a loopback OpenAI-compatible mock. No foreign model is contacted.
 *
 * Output: docs/assets/{icon,shot-light,shot-dark}.png
 */
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { chromium } from "playwright-core";

const ROOT = resolve(import.meta.dirname, "..");
const BIN = join(ROOT, "src-tauri", "target", "release", "g-harness.exe");
const MASTER = join(ROOT, "assets", "icon-master.png");
// The README set is exactly three files under `docs/assets`. Pointing
// `GH_SHOTS_OUT` elsewhere writes the same shots plus the picker diagnostics
// into that directory, so a visual review never dirties the repository.
const OUT = process.env.GH_SHOTS_OUT
  ? resolve(process.env.GH_SHOTS_OUT)
  : join(ROOT, "docs", "assets");
const EXTRA = Boolean(process.env.GH_SHOTS_OUT);

const LIVE_MODEL = process.env.GH_LIVE_MODEL?.trim() || process.env.GH_OLLAMA_MODEL?.trim() || "";
const LIVE_URL = process.env.GH_LIVE_URL?.trim() || "http://127.0.0.1:11434/v1";
const LIVE_KEY = process.env.GH_LIVE_KEY_ENV ? process.env[process.env.GH_LIVE_KEY_ENV]?.trim() || "" : "";
const SHOT = { width: 1440, height: 900 };
const ICON = { size: 256, inset: 62, canvas: 1024 };
const MODEL = LIVE_MODEL || "claude-sonnet-4-5";
const CONNECTION_NAME = process.env.GH_LIVE_NAME?.trim() || (LIVE_MODEL ? "Ollama" : "Gateway");
const PROJECT = "Ink & Paper";
const USER_PROMPT = LIVE_MODEL
  ? "Use the write tool to create release-checklist.md with a 3-item checklist. Remember for this project: always rebuild the release binary before taking UI screenshots because it embeds the frontend. Reply in one short sentence."
  : "Create status.html and open it in Preview.";
const ASSISTANT_DONE = "Saved `status.html` and opened it in Preview.";
const STATUS_HTML = `<!doctype html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Release Readiness</title>
<style>
  :root {
    --bg: #faf9f6; --card: #ffffff; --fg: #1f1e1c; --muted: #72706a;
    --border: #e5e3dc; --ok-bg: #eef7f1; --ok-fg: #1f6b45; --chip: #f3f1ec;
  }
  html[data-theme="dark"] {
    --bg: #181817; --card: #21201e; --fg: #eceae4; --muted: #9b988f;
    --border: rgba(255,255,255,0.09); --ok-bg: rgba(56,161,105,0.16); --ok-fg: #6ee7a8; --chip: #292825;
  }
  * { box-sizing: border-box; }
  body { margin: 0; padding: 24px; background: var(--bg); color: var(--fg); font: 14px/1.5 -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", sans-serif; }
  .eyebrow { font-size: 11px; letter-spacing: .12em; text-transform: uppercase; color: var(--muted); font-weight: 600; }
  h1 { margin: 6px 0 4px; font-size: 20px; font-weight: 600; letter-spacing: -0.02em; }
  .sub { margin: 0 0 18px; color: var(--muted); font-size: 13px; }
  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 10px; margin-bottom: 16px; }
  .metric { background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 12px; }
  .metric .v { font-size: 18px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .metric .l { font-size: 11px; color: var(--muted); margin-top: 2px; }
  .card { background: var(--card); border: 1px solid var(--border); border-radius: 12px; padding: 14px 16px; }
  .row { display: flex; align-items: center; justify-content: space-between; padding: 9px 0; border-bottom: 1px solid var(--border); gap: 10px; }
  .row:last-child { border-bottom: 0; padding-bottom: 0; }
  .row:first-child { padding-top: 0; }
  .name { font-weight: 500; font-size: 13px; }
  .meta { color: var(--muted); font-size: 12px; margin-top: 1px; }
  .pill { font-size: 11px; font-weight: 600; padding: 3px 8px; border-radius: 999px; background: var(--ok-bg); color: var(--ok-fg); white-space: nowrap; }
  .tags { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 14px; }
  .tag { font-size: 11px; padding: 3px 8px; border-radius: 6px; background: var(--chip); color: var(--muted); border: 1px solid var(--border); }
</style>
</head>
<body>
  <div class="eyebrow">Release Readiness</div>
  <h1>G Harness</h1>
  <p class="sub">Hermetic sandbox, reversible PII vault, 7 UI locales, and signed updates.</p>
  <div class="grid">
    <div class="metric"><div class="v">401 / 401</div><div class="l">Rust unit tests</div></div>
    <div class="metric"><div class="v">340 / 340</div><div class="l">Frontend tests</div></div>
    <div class="metric"><div class="v">23 / 23</div><div class="l">Live harness E2E</div></div>
  </div>
  <div class="card">
    <div class="row"><div><div class="name">Sandboxed tools &amp; realpath guard</div><div class="meta">smart / readonly / manual / auto</div></div><span class="pill">Passed</span></div>
    <div class="row"><div><div class="name">Reversible PII vault</div><div class="meta">Regex + optional local ONNX NER</div></div><span class="pill">Passed</span></div>
    <div class="row"><div><div class="name">Signed desktop installers</div><div class="meta">macOS arm64 · x64 · Windows x64</div></div><span class="pill">Ready</span></div>
  </div>
  <div class="tags">
    <span class="tag">English</span><span class="tag">Русский</span><span class="tag">简体中文</span>
    <span class="tag">Français</span><span class="tag">Deutsch</span><span class="tag">Español (ES)</span><span class="tag">Español (LATAM)</span>
  </div>
</body>
</html>`;

// Expected paper colours, derived from the same oklch values declared in src/index.css.
const LIGHT_PAPER_OKLCH = [0.985, 0.003, 85];
const DARK_PAPER_OKLCH = [0.135, 0.004, 85];

for (const path of [BIN, MASTER]) {
  if (!existsSync(path)) {
    throw new Error(`missing ${path} — build the release binary and the icon master first`);
  }
}

const work = mkdtempSync(join(tmpdir(), "gh-shots-"));
for (const dir of ["config", "webview2"]) {
  mkdirSync(join(work, dir), { recursive: true });
}
mkdirSync(OUT, { recursive: true });

// ---------------- loopback model ----------------
const requests = [];
let writeSent = false;
let previewSent = false;

function sse(res, delta, finish = null) {
  res.write(
    `data: ${JSON.stringify({
      id: "chatcmpl-shots",
      object: "chat.completion.chunk",
      created: 0,
      model: MODEL,
      choices: [{ index: 0, delta, finish_reason: finish }],
    })}\n\n`,
  );
}

function lastUser(body) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  const user = [...messages].reverse().find((message) => message.role === "user");
  if (!user) return "";
  if (typeof user.content === "string") return user.content;
  if (Array.isArray(user.content)) {
    return user.content
      .filter((part) => part?.type === "text")
      .map((part) => part.text ?? "")
      .join("\n");
  }
  return "";
}

function proposalReply() {
  const proposal = {
    version: 1,
    summary: "Keep release checks in project rules",
    items: [
      {
        kind: "project_rule",
        operation: "append",
        content: "Always run the release gates before tagging a version.",
        rationale: "ensures every release ships fresh frontend tokens",
        validation: "the next system prompt carries the rule",
      },
    ],
  };
  return `\`\`\`learning-proposal\n${JSON.stringify(proposal, null, 2)}\n\`\`\`\n`;
}

const mock = createServer((req, res) => {
  let raw = "";
  req.on("data", (chunk) => {
    raw += chunk;
  });
  req.on("end", () => {
    let body = {};
    try {
      body = JSON.parse(raw);
    } catch {
      res.writeHead(400).end();
      return;
    }
    requests.push(body);
    const user = lastUser(body);
    res.writeHead(200, {
      "Content-Type": "text/event-stream",
      "Cache-Control": "no-cache",
      Connection: "keep-alive",
    });
    sse(res, { role: "assistant" });
    if (user.includes("G Harness learning reviewer")) {
      sse(res, { content: proposalReply() });
      sse(res, {}, "stop");
    } else if (!writeSent && user.includes("status.html")) {
      writeSent = true;
      sse(res, {
        tool_calls: [
          {
            index: 0,
            id: "call_shots_write",
            type: "function",
            function: {
              name: "write",
              arguments: JSON.stringify({
                path: "status.html",
                content: STATUS_HTML,
              }),
            },
          },
        ],
      });
      sse(res, {}, "tool_calls");
    } else if (writeSent && !previewSent && user.includes("status.html")) {
      previewSent = true;
      sse(res, {
        tool_calls: [
          {
            index: 0,
            id: "call_shots_preview",
            type: "function",
            function: {
              name: "show_preview",
              arguments: JSON.stringify({
                target: "status.html",
                title: "Release Readiness",
              }),
            },
          },
        ],
      });
      sse(res, {}, "tool_calls");
    } else if (user.includes("/learn")) {
      sse(res, { content: "Reviewing the session." });
      sse(res, {}, "stop");
    } else {
      sse(res, { content: ASSISTANT_DONE });
      sse(res, {}, "stop");
    }
    res.write("data: [DONE]\n\n");
    res.end();
  });
});

await new Promise((resolve, reject) => {
  mock.once("error", reject);
  mock.listen(0, "127.0.0.1", resolve);
});
const modelUrl = `http://127.0.0.1:${mock.address().port}/v1`;

function freePort() {
  const server = createServer();
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const port = server.address().port;
      server.close(() => resolve(port));
    });
  });
}

async function waitForCdp(port, timeoutMs = 60_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      if ((await fetch(`http://127.0.0.1:${port}/json/version`)).ok) return;
    } catch {
      // WebView2 is still starting.
    }
    await sleep(250);
  }
  throw new Error(`WebView2 CDP did not open on 127.0.0.1:${port}`);
}

async function waitForPage(browser, timeoutMs = 60_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const pages = browser.contexts().flatMap((context) => context.pages());
    if (pages.length > 0) return pages[0];
    await sleep(200);
  }
  throw new Error("WebView2 did not expose a page");
}

function killTree(pid) {
  if (!pid) return;
  spawnSync("taskkill", ["/F", "/T", "/PID", String(pid)], { stdio: "ignore", windowsHide: true });
}

/** oklch -> sRGB, so the assertion does not depend on how the engine serialises colors. */
function oklchToSrgb(lightness, chroma, hue) {
  const h = (hue * Math.PI) / 180;
  const a = chroma * Math.cos(h);
  const b = chroma * Math.sin(h);
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const linear = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return linear.map((channel) => {
    const value = channel <= 0.0031308 ? 12.92 * channel : 1.055 * channel ** (1 / 2.4) - 0.055;
    return Math.round(Math.min(1, Math.max(0, value)) * 255);
  });
}

/** Paints `var(--background)` through a canvas: engine-independent sRGB bytes. */
async function backgroundPixels(page) {
  return page.evaluate(() => {
    const probe = document.createElement("div");
    probe.style.backgroundColor = "var(--background)";
    document.documentElement.appendChild(probe);
    const resolved = getComputedStyle(probe).backgroundColor;
    probe.remove();
    const canvas = document.createElement("canvas");
    canvas.width = 1;
    canvas.height = 1;
    const context = canvas.getContext("2d");
    context.fillStyle = resolved;
    context.fillRect(0, 0, 1, 1);
    const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
    return [r, g, b];
  });
}

async function expectBackground(page, expected, theme) {
  const actual = await backgroundPixels(page);
  const delta = actual.reduce((worst, channel, index) => Math.max(worst, Math.abs(channel - expected[index])), 0);
  if (delta > 1) {
    throw new Error(
      `${theme} background is rgb(${actual.join(", ")}), expected rgb(${expected.join(", ")}). ` +
        "The release binary embeds the built frontend: rebuild it with " +
        "cargo build --release --features tauri/custom-protocol --manifest-path src-tauri/Cargo.toml",
    );
  }
  return actual;
}

/** Drives the real theme toggle: the boot theme follows the OS, so never assume light. */
async function setTheme(page, theme) {
  const isDark = await page.evaluate(() => document.documentElement.classList.contains("dark"));
  if ((theme === "dark") === isDark) return;
  await page.getByRole("button", { name: "Switch theme" }).click();
  await page.locator(theme === "dark" ? "html.dark" : "html:not(.dark)").waitFor({ timeout: 5_000 });
  await sleep(250);
}

async function captureIcon(page) {
  const dataUrl = `data:image/png;base64,${readFileSync(MASTER).toString("base64")}`;
  const rendered = await page.evaluate(
    async ({ source, size, inset, canvas }) => {
      const image = new Image();
      image.src = source;
      await image.decode();
      const out = document.createElement("canvas");
      out.width = size;
      out.height = size;
      const context = out.getContext("2d");
      context.imageSmoothingEnabled = true;
      context.imageSmoothingQuality = "high";
      const side = canvas - inset * 2;
      context.drawImage(image, inset, inset, side, side, 0, 0, size, size);
      const probe = context.getImageData(0, 0, 1, 1).data;
      return { url: out.toDataURL("image/png"), cornerAlpha: probe[3] };
    },
    { source: dataUrl, ...ICON },
  );
  if (rendered.cornerAlpha !== 0) {
    throw new Error(`icon corner is not transparent (alpha ${rendered.cornerAlpha})`);
  }
  const path = join(OUT, "icon.png");
  writeFileSync(path, Buffer.from(rendered.url.split(",")[1], "base64"));
  return path;
}

/**
 * Diagnostic shots (only when `GH_SHOTS_OUT` redirects the output): the model
 * picker and the tools popover, the two surfaces the README shot keeps closed.
 */
async function captureComposerSurface(page, theme) {
  const picker = page.getByRole("button", { name: /^Model: / });
  await picker.click();
  await page.getByPlaceholder("Search models").waitFor({ timeout: 10_000 });
  const modelsPath = join(OUT, `shot-models-${theme}.png`);
  await page.screenshot({ path: modelsPath, animations: "disabled" });
  await page.keyboard.press("Escape");

  const tools = page.getByRole("button", { name: /^Tools: \d+ active$/ });
  await tools.click();
  await page.getByTestId("composer-skills-count").waitFor({ timeout: 10_000 });
  const toolsPath = join(OUT, `shot-tools-${theme}.png`);
  await page.screenshot({ path: toolsPath, animations: "disabled" });
  await page.keyboard.press("Escape");
  return [modelsPath, toolsPath];
}

/** Hover affordances and one right-click menu, the two sidebar surfaces. */
async function captureSidebarSurfaces(page, theme, projectName) {
  const projectRow = page.locator('aside [role="button"]', { hasText: projectName }).first();
  await projectRow.hover();
  const hoverPath = join(OUT, `shot-project-hover-${theme}.png`);
  await page.screenshot({ path: hoverPath, animations: "disabled" });

  await projectRow.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Rename" }).waitFor({ timeout: 10_000 });
  const menuPath = join(OUT, `shot-context-menu-${theme}.png`);
  await page.screenshot({ path: menuPath, animations: "disabled" });
  await page.keyboard.press("Escape");

  // A chat row: rename, pin, delete — plus the move submenu when the fixture
  // has a second project to move the chat to.
  const chatRow = page.locator('aside [role="button"]', { hasText: "capture-demo" }).first();
  await chatRow.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Pin" }).waitFor({ timeout: 10_000 });
  const moveItem = page.getByRole("menuitem", { name: "Move to project" });
  if ((await moveItem.count()) > 0) await moveItem.hover();
  const chatMenuPath = join(OUT, `shot-chat-menu-${theme}.png`);
  await page.screenshot({ path: chatMenuPath, animations: "disabled" });
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");

  // Selecting text in a message then right-clicking offers both copies.
  await page.evaluate(() => {
    const done = [...document.querySelectorAll("p, div")].find(
      (node) => node.textContent?.trim() === "Checklist saved to capture-demo.md.",
    );
    if (!done) throw new Error("assistant answer not found");
    const range = document.createRange();
    range.selectNodeContents(done);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    done.dispatchEvent(
      new MouseEvent("contextmenu", { bubbles: true, clientX: 700, clientY: 320 }),
    );
  });
  await page.getByRole("menuitem", { name: "Copy selection" }).waitFor({ timeout: 10_000 });
  const messageMenuPath = join(OUT, `shot-message-menu-${theme}.png`);
  await page.screenshot({ path: messageMenuPath, animations: "disabled" });
  await page.keyboard.press("Escape");
  return [hoverPath, menuPath, chatMenuPath, messageMenuPath];
}

let child;
let browser;
let logs = "";
const written = [];

try {
  const debugPort = await freePort();
  child = spawn(BIN, [], {
    cwd: ROOT,
    windowsHide: true,
    env: {
      ...process.env,
      G_HARNESS_CONFIG_DIR: join(work, "config"),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${debugPort}`,
      WEBVIEW2_USER_DATA_FOLDER: join(work, "webview2"),
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (chunk) => {
    logs += chunk.toString();
  });
  child.stderr.on("data", (chunk) => {
    logs += chunk.toString();
  });

  await waitForCdp(debugPort);
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${debugPort}`);
  const page = await waitForPage(browser);
  await page.waitForLoadState("domcontentloaded").catch(() => {});
  await page.setViewportSize(SHOT);

  // ---- model connection ----
  const targetUrl = LIVE_MODEL ? LIVE_URL : modelUrl;
  await page.getByText("Connect a model").first().waitFor({ timeout: 30_000 });
  await page.getByRole("button", { name: "Add connection" }).click();
  await page.getByRole("button", { name: "Custom", exact: true }).click();
  await page.getByPlaceholder("Ollama Cloud").fill(CONNECTION_NAME);
  const providerId =
    process.env.GH_LIVE_PROVIDER?.trim() ||
    (LIVE_MODEL && LIVE_URL.includes("127.0.0.1:11434") ? "ollama" : "custom");
  await page.locator("select").nth(0).selectOption(providerId);
  await page.locator("select").nth(1).selectOption("openai-completions");
  await page.getByPlaceholder("https://ollama.com/v1").fill(targetUrl);
  await page.getByPlaceholder(/Optional/).fill("200000");
  if (!LIVE_MODEL) {
    await page.getByPlaceholder("sk-...").fill("test-key");
  } else if (LIVE_KEY) {
    await page.getByPlaceholder("sk-...").fill(LIVE_KEY);
  }
  const modelInput = page.getByPlaceholder("Add model ID manually");
  await modelInput.fill(MODEL);
  await modelInput.press("Enter");
  await page.getByRole("button", { name: "Save changes" }).click();
  await page.getByText(CONNECTION_NAME).first().waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "Close" }).first().click();

  // ---- project ----
  await page.getByRole("button", { name: "Create project" }).click();
  const projectInput = page.getByPlaceholder("Project name");
  await projectInput.fill(PROJECT);
  await projectInput.press("Enter");
  await page.getByText(PROJECT).first().waitFor({ timeout: 20_000 });
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.locator("#composer-input").waitFor({ timeout: 30_000 });

  // ---- conversation: a real tool call, then a /learn proposal ----
  await page.locator("#composer-input").fill(USER_PROMPT);
  await page.getByRole("button", { name: "Send", exact: true }).click();
  try {
    await page.getByText("requires approval").first().waitFor({ timeout: 45_000 });
  } catch (err) {
    const bodyText = await page.evaluate(() => document.body.innerText.slice(0, 2000)).catch(() => "");
    console.error("--- page text at timeout ---\n" + bodyText);
    throw err;
  }
  await page.getByRole("button", { name: "Allow", exact: true }).click();
  if (LIVE_MODEL) {
    // Wait for the live model turn to settle (Send button re-enabled and no Stop button).
    await page.waitForFunction(
      () => !document.querySelector('button[aria-label="Stop"]'),
      null,
      { timeout: 120_000 },
    );
    await sleep(1000);
  } else {
    await page.getByText("opened it in Preview").first().waitFor({ timeout: 60_000 });
    await page.locator('[data-testid="preview-drawer"]').waitFor({ timeout: 20_000 });
    await page.locator('[data-testid="preview-iframe"]').waitFor({ timeout: 20_000 });
    await sleep(400);
  }

  await page.locator("#composer-input").fill("/learn");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  if (LIVE_MODEL) {
    await page.getByRole("button", { name: /Apply selected/ }).first().waitFor({ timeout: 120_000 });
    await page.waitForFunction(
      () => !document.querySelector('button[aria-label="Stop"]'),
      null,
      { timeout: 120_000 },
    );
    await sleep(800);
  } else {
    await page.getByText("Learning proposal").first().waitFor({ timeout: 60_000 });
  }

  // The turn is one collapsed activity block, so the tool call is already one
  // line: no card to collapse before the shot. Assert that it stays closed so a
  // future change cannot silently push the /learn card below the fold.
  const activityToggle = page.locator('[data-testid="activity-toggle"]').first();
  await activityToggle.waitFor({ timeout: 30_000 });
  if ((await activityToggle.getAttribute("data-state")) === "open") {
    await activityToggle.click();
  }

  // Frame the thread: from the top in deterministic mock mode, or scrolled to
  // the bottom in live mode so the real /learn proposal card is fully visible.
  await page.evaluate((scrollToBottom) => {
    const list = document.getElementById("message-list");
    if (!list) throw new Error("message list not found");
    list.scrollTop = scrollToBottom ? list.scrollHeight : 0;
  }, Boolean(LIVE_MODEL));
  await page.evaluate(() => document.fonts.ready);
  await sleep(500);

  // Nothing may be cut off in deterministic mock mode; in live mode scroll to show the /learn card cleanly.
  if (!LIVE_MODEL) {
    const listState = await page.evaluate(() => {
      const list = document.getElementById("message-list");
      if (!list) throw new Error("message list not found");
      return { scrollHeight: list.scrollHeight, clientHeight: list.clientHeight };
    });
    if (listState.scrollHeight > listState.clientHeight + 1) {
      throw new Error(
        `the thread is cut off: content ${listState.scrollHeight}px in a ${listState.clientHeight}px list`,
      );
    }
    const applyButton = page.getByRole("button", { name: /Apply selected/ });
    if ((await applyButton.count()) === 0) throw new Error("/learn card has no apply button");
    const applyBox = await applyButton.first().boundingBox();
    if (!applyBox || applyBox.y + applyBox.height > SHOT.height) {
      throw new Error(`/learn card is clipped: ${JSON.stringify(applyBox)} in a ${SHOT.height}px viewport`);
    }
  }
  const clipped = await page.evaluate(() => ({
    horizontal: document.documentElement.scrollWidth > window.innerWidth,
  }));
  if (clipped.horizontal) throw new Error("the page overflows horizontally");

  async function syncPreviewTheme(theme) {
    const previewFrame = page.frames().find((frame) => frame.url().includes("/p/"));
    if (previewFrame) {
      await previewFrame
        .evaluate((nextTheme) => {
          document.documentElement.dataset.theme = nextTheme;
        }, theme)
        .catch(() => {});
      await sleep(150);
    }
  }

  // ---- light ----
  await setTheme(page, "light");
  await syncPreviewTheme("light");
  const lightBackground = await expectBackground(page, oklchToSrgb(...LIGHT_PAPER_OKLCH), "light");
  const lightPath = join(OUT, "shot-light.png");
  await page.screenshot({ path: lightPath, animations: "disabled" });
  const lightExtras = EXTRA ? await captureComposerSurface(page, "light") : [];
  if (EXTRA) lightExtras.push(...(await captureSidebarSurfaces(page, "light", PROJECT)));
  // ---- dark ----
  await setTheme(page, "dark");
  await syncPreviewTheme("dark");
  const darkBackground = await expectBackground(page, oklchToSrgb(...DARK_PAPER_OKLCH), "dark");
  const darkPath = join(OUT, "shot-dark.png");
  await page.screenshot({ path: darkPath, animations: "disabled" });
  const darkExtras = EXTRA ? await captureComposerSurface(page, "dark") : [];
  if (EXTRA) darkExtras.push(...(await captureSidebarSurfaces(page, "dark", PROJECT)));

  written.push(await captureIcon(page), lightPath, darkPath, ...lightExtras, ...darkExtras);

  console.log(
    JSON.stringify(
      {
        ok: true,
        viewport: SHOT,
        tokens: { light: lightBackground, dark: darkBackground },
        modelRequests: requests.length,
        files: written.map((path) => ({ path, bytes: readFileSync(path).length })),
      },
      null,
      2,
    ),
  );
} catch (error) {
  console.error(error);
  console.error("--- g-harness log tail ---");
  console.error(logs.split(/\r?\n/).slice(-60).join("\n"));
  process.exitCode = 1;
} finally {
  if (browser) await browser.close().catch(() => {});
  if (child?.pid) {
    killTree(child.pid);
    await sleep(500);
  }
  mock.close();
  try {
    rmSync(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  } catch {
    // Best effort on Windows locks; the temp directory is unique per run.
  }
}
