import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { chromium } from "playwright-core";

const ROOT = resolve(import.meta.dirname, "..");
const BIN = join(ROOT, "src-tauri", "target", "release", "g-harness.exe");
const MODEL = "mock-model";
const PROJECT_RULE = "GUI learned rule marker: always name the source.";
const PROJECT_RULE_2 = "GUI learned rule marker: run the release GUI gate last.";
const SKILL_NAME = "GUI Learned Skill";
const SKILL_DESCRIPTION = "Created by the live GUI E2E";
const GLOBAL_SKILL_NAME = "GUI Global Skill";
const GLOBAL_SKILL_DESCRIPTION = "Global skill created from the project chat";

if (!existsSync(BIN)) {
  throw new Error(
    `g-harness.exe is missing at ${BIN}. Run: cargo build --release --manifest-path src-tauri/Cargo.toml`,
  );
}

const work = mkdtempSync(join(tmpdir(), "gh-gui-e2e-"));
const configDir = join(work, "config");
const projectDir = join(work, "project");
const webviewDir = join(work, "webview2");
for (const dir of [configDir, projectDir, webviewDir]) {
  if (!existsSync(dir)) {
    const { mkdirSync } = await import("node:fs");
    mkdirSync(dir, { recursive: true });
  }
}
writeFileSync(join(projectDir, "seed.txt"), "seed", "utf8");

const requests = [];
let toolSent = false;
let bashSent = false;

function sse(res, delta, finish = null) {
  res.write(
    `data: ${JSON.stringify({
      id: "chatcmpl-gui",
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

function systemText(body) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  const system = messages.find((message) => message.role === "system");
  return typeof system?.content === "string" ? system.content : "";
}

function proposalReply() {
  return `Review complete.\n\n\`\`\`learning-proposal\n${JSON.stringify(
    {
      version: 1,
      summary: "Store the verified GUI lessons",
      items: [
        {
          kind: "project_rule",
          operation: "append",
          content: PROJECT_RULE,
          rationale: "the user asked for a source on every claim",
          validation: "the next system prompt contains the rule",
        },
        {
          kind: "project_rule",
          operation: "append",
          content: PROJECT_RULE_2,
          rationale: "the release order was corrected in the live session",
          validation: "the next system prompt contains both rules",
        },
        {
          kind: "project_skill",
          operation: "create",
          slug: "gui-learned-skill",
          name: SKILL_NAME,
          description: SKILL_DESCRIPTION,
          content: [
            `# ${SKILL_NAME}`,
            "",
            "```bash",
            "npm.cmd run build",
            "npm.cmd run verify:gui",
            "```",
            "",
            "```html",
            '<button data-testid="release">Release</button>',
            "```",
          ].join("\n"),
          rationale: "the same check repeats",
          validation: "the next system prompt lists the skill",
        },
        {
          kind: "global_skill",
          operation: "create",
          slug: "gui-global-skill",
          name: GLOBAL_SKILL_NAME,
          description: GLOBAL_SKILL_DESCRIPTION,
          content: [
            `# ${GLOBAL_SKILL_NAME}`,
            "",
            "```bash",
            "npm.cmd run check",
            "```",
            "",
            "```html",
            '<span data-testid="global-release">Global</span>',
            "```",
          ].join("\n"),
          rationale: "the global lesson applies to every project",
          validation: "the current project sees the skill on the next turn",
        },
      ],
    },
    null,
    2,
  )}\n\`\`\`\n`;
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
    } else if (!toolSent && user.includes("Write")) {
      toolSent = true;
      sse(res, { content: "I will write the file first." });
      sse(res, {
        tool_calls: [
          {
            index: 0,
            id: "call_gui_write",
            type: "function",
            function: {
              name: "write",
              arguments: JSON.stringify({
                path: "e2e.txt",
                content: "gui-e2e-content",
              }),
            },
          },
        ],
      });
      sse(res, {}, "tool_calls");
    } else if (user.trim() === "verify") {
      if (!bashSent) {
        bashSent = true;
        sse(res, { content: "Running the loopback check." });
        sse(res, {
          tool_calls: [
            {
              index: 0,
              id: "call_gui_bash",
              type: "function",
              function: {
                name: "bash",
                arguments: JSON.stringify({ command: "echo gui-log" }),
              },
            },
          ],
        });
        sse(res, {}, "tool_calls");
      } else {
        sse(res, { content: "verified" });
        sse(res, {}, "stop");
      }
    } else if (user.trim() === "show openui") {
      sse(res, {
        content: [
          "Here is the live OpenUI card:",
          "",
          "```openui",
          'root = Card([kpis, tbl, form], "Live OpenUI Check", "KPI, table, and validated form")',
          'kpis = Stack([rev], "horizontal", "md")',
          'rev = Metric("Revenue", "$4.28M", "+12%", "success")',
          'tbl = Table(["Region", "Orders"], [["EMEA", 412], ["APAC", 289]])',
          'form = Form("e2e_filter", [owner, period, submitBtn])',
          'owner = Field("owner", "Owner", "text", "Enter owner", null, "", { required: true })',
          'period = Field("period", "Period", "select", null, ["Q3", "Q4"], "Q4")',
          'submitBtn = Button("Apply filter", @ToAssistant("Apply live OpenUI filter", { scope: "q4" }), "default", true)',
          "```",
        ].join("\n"),
      });
      sse(res, {}, "stop");
    } else if (user.includes("Apply live OpenUI filter")) {
      sse(res, { content: "OpenUI action received." });
      sse(res, {}, "stop");
    } else {
      sse(res, { content: "GUI write complete." });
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
const mockPort = mock.address().port;
const modelUrl = `http://127.0.0.1:${mockPort}/v1`;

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
      const response = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (response.ok) return;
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
  spawnSync("taskkill", ["/F", "/T", "/PID", String(pid)], {
    stdio: "ignore",
    windowsHide: true,
  });
}

let child;
let browser;
let logs = "";
try {
  const debugPort = await freePort();
  child = spawn(BIN, [], {
    cwd: ROOT,
    windowsHide: true,
    env: {
      ...process.env,
      G_HARNESS_CONFIG_DIR: configDir,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${debugPort}`,
      WEBVIEW2_USER_DATA_FOLDER: webviewDir,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (chunk) => {
    logs += chunk.toString();
  });
  child.stderr.on("data", (chunk) => {
    logs += chunk.toString();
  });
  child.once("exit", (code) => {
    if (code !== 0 && code !== null) logs += `\n[g-harness exited ${code}]`;
  });

  await waitForCdp(debugPort);
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${debugPort}`);
  const page = await waitForPage(browser);
  await page.waitForLoadState("domcontentloaded").catch(() => {});

  try {
    await page.getByText("Connect a model").first().waitFor({ timeout: 30_000 });
  } catch (error) {
    console.error(`[gui] url=${page.url()}`);
    const body = await page.locator("body").innerText().catch(() => "");
    console.error(body.slice(0, 2000));
    if (page.url().startsWith("chrome-error://")) {
      throw new Error(
        "g-harness.exe opened the dev URL. Rebuild it with: cargo build --release --features tauri/custom-protocol --manifest-path src-tauri/Cargo.toml",
      );
    }
    throw error;
  }
  await page.getByRole("button", { name: "Add connection" }).click();
  await page.getByRole("button", { name: "Custom", exact: true }).click();
  await page.getByPlaceholder("Ollama Cloud").fill("Loopback E2E");
  await page.locator("select").nth(0).selectOption("custom");
  await page.locator("select").nth(1).selectOption("openai-completions");
  await page.getByPlaceholder("https://ollama.com/v1").fill(modelUrl);
  await page.getByPlaceholder(/Optional/).fill("128000");
  await page.getByPlaceholder("sk-...").fill("test-key");
  const modelInput = page.getByPlaceholder("Add model ID manually");
  await modelInput.fill(MODEL);
  await modelInput.press("Enter");
  await page.getByRole("button", { name: "Save changes" }).click();
  await page.getByText("Loopback E2E").first().waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "Close" }).first().click();

  await page.getByRole("button", { name: "Create project" }).click();
  const projectInput = page.getByPlaceholder("Project name");
  await projectInput.fill("GUI E2E");
  await projectInput.press("Enter");
  await page.getByText("GUI E2E").first().waitFor({ timeout: 20_000 });

  // Right-click must open the app's own menu, not the WebView2 browser menu.
  const projectRow = page.locator('aside [role="button"]', { hasText: "GUI E2E" }).first();
  await projectRow.click({ button: "right" });
  await page.getByRole("menuitem", { name: "New chat in project" }).waitFor({ timeout: 10_000 });
  await page.getByRole("menuitem", { name: "Project settings" }).waitFor({ timeout: 10_000 });
  await page.keyboard.press("Escape");

  // The frameless window is driven by our own title bar.
  await page.getByRole("button", { name: "Minimize window" }).waitFor({ timeout: 10_000 });
  await page.getByRole("button", { name: "Maximize window" }).click();
  await page.getByRole("button", { name: "Restore window" }).waitFor({ timeout: 10_000 });
  await page.getByRole("button", { name: "Restore window" }).click();
  await page.getByRole("button", { name: "Maximize window" }).waitFor({ timeout: 10_000 });
  const maximized = await page.evaluate(() =>
    window.__TAURI_INTERNALS__.invoke("plugin:window|is_maximized"),
  );
  if (maximized !== false) throw new Error("The window did not restore after maximizing");

  // A double click anywhere on the drag strip is Tauri's own maximise/restore.
  const dragStrip = page.locator('header[data-tauri-drag-region="deep"]').first();
  const isMaximized = () =>
    page.evaluate(() => window.__TAURI_INTERNALS__.invoke("plugin:window|is_maximized"));
  await dragStrip.dblclick({ position: { x: 600, y: 18 } });
  await page.getByRole("button", { name: "Restore window" }).waitFor({ timeout: 10_000 });
  if ((await isMaximized()) !== true) {
    throw new Error("A double click on the drag region did not maximize the window");
  }
  await page.getByRole("button", { name: "Restore window" }).click();
  await page.getByRole("button", { name: "Maximize window" }).waitFor({ timeout: 10_000 });

  const projectId = await page.evaluate(async () => {
    const data = await window.__TAURI_INTERNALS__.invoke("get_bootstrap");
    const project = data.projects.find((item) => item.name === "GUI E2E");
    if (!project) throw new Error("Project was not created");
    return project.id;
  });
  await page.evaluate(
    async ({ projectId, folder }) => {
      await window.__TAURI_INTERNALS__.invoke("add_project_folder", {
        projectId,
        folderPath: folder,
      });
    },
    { projectId, folder: projectDir },
  );
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.locator("#composer-input").waitFor({ timeout: 30_000 });

  await page.locator("#composer-input").fill("Write e2e.txt with GUI content");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  // The whole turn is one collapsed block: the intermediate comment is inside
  // it, and the approval is outside, so it never needs an expansion to be seen.
  const activity = page.locator('[data-testid="activity-toggle"]').first();
  await activity.waitFor({ timeout: 60_000 });
  await page.getByText("requires approval").first().waitFor({ timeout: 60_000 });
  if ((await page.getByText("I will write the file first.").count()) !== 0) {
    throw new Error("The intermediate step leaked outside the collapsed activity block");
  }
  await page.locator('[data-testid="approval-allow-session"]').waitFor({ timeout: 10_000 });
  await page.getByRole("button", { name: "Allow", exact: true }).click();

  const written = join(projectDir, "e2e.txt");
  const writeDeadline = Date.now() + 30_000;
  while (Date.now() < writeDeadline) {
    if (existsSync(written) && readFileSync(written, "utf8") === "gui-e2e-content") break;
    await sleep(100);
  }
  if (!existsSync(written) || readFileSync(written, "utf8") !== "gui-e2e-content") {
    throw new Error("The approved write did not create the project file");
  }
  await page.getByText("GUI write complete.").first().waitFor({ timeout: 30_000 });

  await activity.click();
  await page.getByText("I will write the file first.").first().waitFor({ timeout: 30_000 });
  await page.getByText("write", { exact: true }).first().waitFor({ timeout: 30_000 });

  await page.locator("#composer-input").fill("/learn");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await page.getByText("Learning proposal").first().waitFor({ timeout: 60_000 });
  // MCP servers and skills now live in one "Tools" popover, so the count
  // is read from its skills header instead of a standalone composer pill.
  const toolsButton = page.getByRole("button", { name: /^Tools: \d+ active$/ });
  const countSkills = (label) => Number(label?.match(/(\d+)/)?.[1] ?? -1);
  const skillsCounter = page.locator('[data-testid="composer-skills-count"]');
  const readSkills = async () => {
    await toolsButton.click();
    await skillsCounter.waitFor({ timeout: 10_000 });
    const label = await skillsCounter.innerText();
    await page.keyboard.press("Escape");
    await skillsCounter.waitFor({ state: "detached", timeout: 10_000 });
    return label;
  };
  const skillsBefore = await readSkills();
  await page.getByRole("button", { name: /Apply selected \(4\)/ }).click();
  await page.getByText("Applied").first().waitFor({ timeout: 30_000 });
  let skillsAfter = skillsBefore;
  const skillDeadline = Date.now() + 30_000;
  while (Date.now() < skillDeadline && countSkills(skillsAfter) <= countSkills(skillsBefore)) {
    skillsAfter = await readSkills();
    if (countSkills(skillsAfter) > countSkills(skillsBefore)) break;
    await sleep(100);
  }
  if (countSkills(skillsAfter) <= countSkills(skillsBefore)) {
    throw new Error(`Skill counter did not grow: ${skillsBefore} -> ${skillsAfter}`);
  }

  await page.reload({ waitUntil: "domcontentloaded" });
  await page.locator("#composer-input").waitFor({ timeout: 30_000 });
  const sessionTitle = await page.evaluate(async (expectedProjectId) => {
    const data = await window.__TAURI_INTERNALS__.invoke("get_bootstrap");
    const session = data.sessions.find((item) => item.projectId === expectedProjectId);
    if (!session) throw new Error("The learn chat was not persisted");
    return session.title;
  }, projectId);
  await page.getByText(sessionTitle, { exact: true }).first().click();
  await page.getByText("Learning proposal").first().waitFor({ timeout: 30_000 });
  await page.getByText("Applied").first().waitFor({ timeout: 30_000 });
  if ((await page.getByRole("button", { name: /Apply selected/ }).count()) !== 0) {
    throw new Error("The apply button returned after a reload");
  }

  await page.getByLabel("Settings for project GUI E2E").click();
  await page.locator("#project-rules textarea").waitFor({ timeout: 20_000 });
  const rules = await page.locator("#project-rules textarea").inputValue();
  if (!rules.includes(PROJECT_RULE) || !rules.includes(PROJECT_RULE_2)) {
    throw new Error(`Project rules do not contain both learned rules: ${rules}`);
  }
  await page.getByText(SKILL_NAME).first().waitFor({ timeout: 20_000 });
  await page.getByText(GLOBAL_SKILL_NAME).first().waitFor({ timeout: 20_000 });

  await page.getByRole("button", { name: "To chats" }).click();
  await page.locator("#composer-input").waitFor({ state: "visible", timeout: 20_000 });
  await page.locator("#composer-input").fill("verify");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const verifyDeadline = Date.now() + 60_000;
  while (Date.now() < verifyDeadline) {
    if (requests.some((request) => lastUser(request).trim() === "verify")) break;
    await sleep(100);
  }
  if (!requests.some((request) => lastUser(request).trim() === "verify")) {
    throw new Error("The verify prompt never reached the loopback model");
  }
  await page.getByText("requires approval").first().waitFor({ timeout: 60_000 });
  await page.getByRole("button", { name: "Allow", exact: true }).click();
  await page.getByText("verified").first().waitFor({ timeout: 60_000 });

  // Regular foreground bash commands must NOT appear in the background tasks
  // pill; their full log opens in the output drawer from the ActivityBlock row.
  const bgPillCount = await page.locator('[data-testid="bg-tasks-pill"]').count();
  if (bgPillCount !== 0) {
    throw new Error(`Expected no background tasks pill for foreground bash, found ${bgPillCount}`);
  }
  await page.locator('[data-testid="activity-toggle"]').last().click();
  await page.getByRole("button", { name: "Log", exact: true }).last().click();
  await page.getByText("Task Output").first().waitFor({ timeout: 30_000 });
  await page.getByText("gui-log").first().waitFor({ timeout: 30_000 });

  // --- resizable panels -----------------------------------------------------
  const boxOf = async (testId) => {
    const box = await page.locator(`[data-testid="${testId}"]`).boundingBox();
    if (!box) throw new Error(`[data-testid="${testId}"] has no box`);
    return box;
  };
  const stored = (key) =>
    page.evaluate((name) => Number.parseInt(window.localStorage.getItem(name) ?? "", 10), key);
  const dragBy = async (testId, deltaX, steps = 6) => {
    const handle = await boxOf(testId);
    const startX = handle.x + Math.floor(handle.width / 2);
    const startY = handle.y + Math.floor(handle.height / 2);
    await page.mouse.move(startX, startY);
    await page.mouse.down();
    // Several moves, so the pointer-capture path is exercised, not just one jump.
    for (let step = 1; step <= steps; step += 1) {
      await page.mouse.move(startX + Math.round((deltaX * step) / steps), startY);
    }
    await page.mouse.up();
  };

  const drawerBefore = await boxOf("task-drawer");
  await dragBy("task-drawer-resize", -64);
  const drawerAfter = await boxOf("task-drawer");
  const drawerGrew = drawerAfter.width - drawerBefore.width;
  if (Math.abs(drawerGrew - 64) > 4) {
    throw new Error(
      `Dragging the task drawer's left edge by -64 px changed it by ${drawerGrew} px`,
    );
  }
  const storedDrawer = await stored("gh.taskDrawerWidth");
  if (Math.abs(storedDrawer - drawerAfter.width) > 4) {
    throw new Error(
      `gh.taskDrawerWidth is ${storedDrawer}, the drawer is ${drawerAfter.width} px wide`,
    );
  }

  await page.getByRole("button", { name: "Close output panel" }).click();
  await page.getByText("Task Output").first().waitFor({ state: "detached", timeout: 10_000 });

  const sidebarBefore = await boxOf("sidebar");
  const brandBefore = await boxOf("titlebar-brand");
  await dragBy("sidebar-resize", 42);
  const sidebarAfter = await boxOf("sidebar");
  const brandAfter = await boxOf("titlebar-brand");
  const sidebarGrew = sidebarAfter.width - sidebarBefore.width;
  if (Math.abs(sidebarGrew - 42) > 4) {
    throw new Error(`Dragging the sidebar's right edge by 42 px changed it by ${sidebarGrew} px`);
  }
  if (Math.abs(brandAfter.width - sidebarAfter.width) > 2) {
    throw new Error(
      `The title bar brand is ${brandAfter.width} px over a ${sidebarAfter.width} px sidebar`,
    );
  }
  if (Math.abs((await stored("gh.sidebarWidth")) - sidebarAfter.width) > 4) {
    throw new Error("gh.sidebarWidth does not match the dragged sidebar");
  }

  // A double click on the handle returns the panel to its 288 px default.
  await page.locator('[data-testid="sidebar-resize"]').dblclick();
  const resetSidebar = await boxOf("sidebar");
  if (Math.abs(resetSidebar.width - 288) > 2) {
    throw new Error(`A double click left the sidebar at ${resetSidebar.width} px, not 288`);
  }
  // Back to the dragged width: the reload below proves it was persisted.
  await dragBy("sidebar-resize", 42);
  const persistedSidebar = (await boxOf("sidebar")).width;

  const last = requests.at(-1);
  const system = systemText(last);
  if (!system.includes(PROJECT_RULE) || !system.includes(PROJECT_RULE_2)) {
    console.error(
      requests.map((request) => ({
        user: lastUser(request).slice(0, 80),
        hasRule: systemText(request).includes(PROJECT_RULE),
        hasSecondRule: systemText(request).includes(PROJECT_RULE_2),
        hasSkill: systemText(request).includes(SKILL_NAME),
        hasGlobalSkill: systemText(request).includes(GLOBAL_SKILL_NAME),
      })),
    );
    throw new Error("The next live request did not carry both learned project rules");
  }
  if (!system.includes(SKILL_NAME) || !system.includes(SKILL_DESCRIPTION)) {
    throw new Error("The next live request did not carry the learned project skill");
  }
  if (!system.includes(GLOBAL_SKILL_NAME) || !system.includes(GLOBAL_SKILL_DESCRIPTION)) {
    throw new Error("The next live request did not carry the auto-enabled global skill");
  }

  // Drag-and-drop is driven by the OS, so the check injects Tauri's own drag
  // events: the composer must show the hint on enter and attach the dropped
  // file on drop, through the same backend command the paperclip ultimately uses.
  const droppedPath = join(projectDir, "seed.txt");
  const emitDrag = (event, payload) =>
    page.evaluate(
      async ({ name, body }) => {
        await window.__TAURI_INTERNALS__.invoke("plugin:event|emit", {
          event: name,
          payload: body,
        });
      },
      { name: event, body: payload },
    );
  await emitDrag("tauri://drag-enter", { paths: [droppedPath], position: { x: 40, y: 40 } });
  await page.getByText("Drop files to attach").waitFor({ timeout: 10_000 });
  await emitDrag("tauri://drag-drop", { paths: [droppedPath], position: { x: 40, y: 40 } });
  await page.getByText("seed.txt", { exact: true }).first().waitFor({ timeout: 10_000 });
  if ((await page.getByText("Drop files to attach").count()) !== 0) {
    throw new Error("The drop hint stayed visible after the drop");
  }

  // Both widths must come back after a reload: they live in localStorage, not
  // in component state. The chat is found by its command, not by "the newest
  // session", so the check cannot drift onto another chat.
  const commandChat = await page.evaluate(async () => {
    const data = await window.__TAURI_INTERNALS__.invoke("get_bootstrap");
    for (const session of data.sessions) {
      const messages = await window.__TAURI_INTERNALS__.invoke("get_messages", {
        sessionId: session.id,
      });
      if (JSON.stringify(messages).includes("echo gui-log")) return session.title;
    }
    throw new Error("The chat that ran the loopback command is gone");
  });
  await page.reload({ waitUntil: "domcontentloaded" });
  const commandChatRow = page.getByText(commandChat, { exact: true }).first();
  await commandChatRow.waitFor({ timeout: 30_000 });
  await commandChatRow.click();
  await page.locator("#composer-input").waitFor({ timeout: 30_000 });
  const reloadedSidebar = await boxOf("sidebar");
  if (Math.abs(reloadedSidebar.width - persistedSidebar) > 2) {
    throw new Error(
      `The sidebar came back at ${reloadedSidebar.width} px, not ${persistedSidebar}`,
    );
  }
  const reloadedPill = page.getByRole("button", { name: /^Chat tasks: / });
  // The command pill only tracks live turns; a history-loaded chat opens the
  // same drawer through the activity row's "Log" button.
  if ((await reloadedPill.count()) > 0) {
    await reloadedPill.click();
    await page.getByRole("menuitem", { name: /echo gui-log/ }).click();
  } else {
    await page.locator('[data-testid="activity-toggle"]').last().click();
    await page.getByRole("button", { name: "Log" }).last().click();
  }
  const reloadedDrawer = await boxOf("task-drawer");
  if (Math.abs(reloadedDrawer.width - drawerAfter.width) > 2) {
    throw new Error(
      `The task drawer came back at ${reloadedDrawer.width} px, not ${drawerAfter.width}`,
    );
  }
  await page.getByRole("button", { name: "Close output panel" }).click();

  // --- Docked composer project/folder switcher ------------------------------
  const projectSwitcher = page.locator('[data-testid="composer-project-switcher"]');
  await projectSwitcher.waitFor({ timeout: 10_000 });
  if (!(await projectSwitcher.innerText()).includes("GUI E2E")) {
    throw new Error(`Expected project switcher to show GUI E2E, got: ${await projectSwitcher.innerText()}`);
  }
  const folderSwitcher = page.locator('[data-testid="composer-folder-switcher"]');
  await folderSwitcher.waitFor({ timeout: 10_000 });
  if (!(await folderSwitcher.innerText()).includes("project")) {
    throw new Error(`Expected folder switcher to show project, got: ${await folderSwitcher.innerText()}`);
  }
  await projectSwitcher.click();
  await page.getByRole("menuitem", { name: "Outside projects" }).click();
  await page.waitForFunction(
    () =>
      document
        .querySelector('[data-testid="composer-project-switcher"]')
        ?.textContent?.includes("Outside projects"),
    { timeout: 10_000 },
  );
  await projectSwitcher.click();
  await page.getByRole("menuitem", { name: /GUI E2E/ }).click();
  await page.waitForFunction(
    () =>
      document
        .querySelector('[data-testid="composer-project-switcher"]')
        ?.textContent?.includes("GUI E2E"),
    { timeout: 10_000 },
  );

  // --- Live OpenUI block, form validation, and @ToAssistant round-trip -------
  await page.locator("#composer-input").fill("show openui");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const openUiBlock = page.locator('[data-testid="openui-block"]').last();
  await openUiBlock.waitFor({ timeout: 30_000 });
  await openUiBlock.getByText("Live OpenUI Check").waitFor({ timeout: 10_000 });
  await openUiBlock.getByText("$4.28M").waitFor({ timeout: 10_000 });
  await openUiBlock.getByText("EMEA").waitFor({ timeout: 10_000 });

  const rootCardBorder = await openUiBlock
    .locator("section")
    .first()
    .evaluate((el) => window.getComputedStyle(el).borderTopWidth);
  if (rootCardBorder !== "0px") {
    throw new Error(`Top-level OpenUI Card still has a duplicate border: ${rootCardBorder}`);
  }

  const requestsBeforeInvalidSubmit = requests.length;
  await openUiBlock.getByRole("button", { name: "Apply filter" }).click();
  await sleep(300);
  if (requests.length !== requestsBeforeInvalidSubmit) {
    throw new Error("OpenUI form submitted despite an empty required field");
  }

  await openUiBlock.getByLabel("Owner").fill("Ada");
  await openUiBlock.getByRole("button", { name: "Apply filter" }).click();
  await page.getByText("OpenUI action received.").first().waitFor({ timeout: 30_000 });

  const openUiActionRequest = requests.find((request) =>
    lastUser(request).includes("Apply live OpenUI filter"),
  );
  if (!openUiActionRequest) {
    throw new Error("OpenUI @ToAssistant action never reached the loopback model");
  }
  const openUiActionText = lastUser(openUiActionRequest);
  if (
    !openUiActionText.includes("owner: Ada") ||
    !openUiActionText.includes("period: Q4") ||
    !openUiActionText.includes("scope: q4") ||
    openUiActionText.includes("```") ||
    openUiActionText.includes("**")
  ) {
    throw new Error(`Unexpected OpenUI action message format: ${openUiActionText}`);
  }
  if (process.env.G_HARNESS_GUI_SCREENSHOT) {
    await page.screenshot({ path: process.env.G_HARNESS_GUI_SCREENSHOT });
  }

  // --- built-in Preview / Browser drawer ------------------------------------
  writeFileSync(join(projectDir, "preview-check.html"), "<!doctype html><h1>GUI Preview OK</h1>");
  await page.locator('[data-testid="titlebar-preview-toggle"]').click();
  await page.locator('[data-testid="preview-drawer"]').waitFor({ timeout: 10_000 });
  await page.locator('[data-testid="preview-address"]').fill("preview-check.html");
  await page.locator('[data-testid="preview-go"]').click();
  const previewFrame = page.frameLocator('[data-testid="preview-iframe"]');
  await previewFrame.getByText("GUI Preview OK").waitFor({ timeout: 15_000 });
  const previewSrc = await page.locator('[data-testid="preview-iframe"]').getAttribute("src");
  if (!previewSrc || !previewSrc.startsWith("http://127.0.0.1:")) {
    throw new Error(`Expected loopback preview server URL, got: ${previewSrc}`);
  }
  await page.locator('[data-testid="preview-close"]').click();
  await page.locator('[data-testid="preview-drawer"]').waitFor({ state: "detached", timeout: 10_000 });

  // --- EN <-> RU live language switch & SQLite persistence ------------------
  await page.locator("aside").getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: /Appearance/ }).click();
  await page.getByRole("button", { name: "Русский", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Новый чат Ctrl N" }).waitFor({ timeout: 10_000 });
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.getByRole("button", { name: "Новый чат Ctrl N" }).waitFor({ timeout: 20_000 });
  await page.locator("aside").getByRole("button", { name: "Настройки", exact: true }).click();
  await page.getByRole("button", { name: /Внешний вид/ }).click();
  await page.getByRole("button", { name: "English", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "New chat Ctrl N" }).waitFor({ timeout: 10_000 });

  console.log(
    JSON.stringify(
      {
        ok: true,
        mockRequests: requests.length,
        projectFile: written,
        learnedRules: [PROJECT_RULE, PROJECT_RULE_2],
        learnedSkills: [SKILL_NAME, GLOBAL_SKILL_NAME],
        skillCounter: { before: skillsBefore, after: skillsAfter },
        openUi: {
          rootCardBorder,
          requiredValidationBlocked: true,
          actionMessage: openUiActionText,
        },
        composerContextBar: {
          project: "GUI E2E",
          folder: "project",
          switchedToOutsideAndBack: true,
        },
        windowFrame: {
          controls: "minimize/maximize/close",
          restored: true,
          doubleClick: "drag region maximizes and the restore button brings it back",
        },
        contextMenu: { project: ["New chat in project", "Project settings"] },
        dragDrop: { hint: "shown on enter", attached: "seed.txt" },
        i18n: { default: "en", switchedAndPersisted: "ru", restored: "en" },
        panelResize: {
          sidebar: { from: sidebarBefore.width, to: sidebarAfter.width, reset: 288 },
          taskDrawer: { from: drawerBefore.width, to: drawerAfter.width },
          persistedAfterReload: {
            sidebar: reloadedSidebar.width,
            taskDrawer: reloadedDrawer.width,
          },
        },
        previewDrawer: {
          loaded: previewSrc,
          renderedText: "GUI Preview OK",
        },
      },
      null,
      2,
    ),
  );
} catch (error) {
  console.error(error);
  console.error("--- g-harness log tail ---");
  console.error(logs.split(/\r?\n/).slice(-80).join("\n"));
  process.exitCode = 1;
} finally {
  try {
    if (browser) await browser.close().catch(() => {});
  } catch {
    // ignore
  }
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
