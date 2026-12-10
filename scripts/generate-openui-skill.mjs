import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

process.env.OPENUI_TELEMETRY_DISABLED = "1";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outPath = resolve(root, "src-tauri/resources/skills/interactive-ui/SKILL.md");

const server = await createServer({
  root,
  server: { middlewareMode: true },
  appType: "custom",
  logLevel: "error",
});

try {
  const mod = await server.ssrLoadModule("/src/lib/openui/catalog.tsx");
  const markdown = mod.buildOpenUiSkillMarkdown().replace(/\r\n/g, "\n");
  mkdirSync(dirname(outPath), { recursive: true });
  writeFileSync(outPath, markdown, "utf8");
  console.log(`Generated ${outPath} (${markdown.length} bytes)`);
} finally {
  await server.close();
}
