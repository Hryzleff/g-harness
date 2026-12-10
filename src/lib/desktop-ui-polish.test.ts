import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

function readJson<T>(relative: string): T {
  return JSON.parse(readFileSync(fileURLToPath(new URL(relative, import.meta.url)), "utf8")) as T;
}

const tauriConfig = readJson<{
  app: { windows: Array<Record<string, unknown>> };
}>("../../src-tauri/tauri.conf.json");

const capabilities = readJson<{
  permissions: string[];
}>("../../src-tauri/capabilities/default.json");

describe("frameless desktop window configuration", () => {
  it("disables native window decorations in tauri.conf.json", () => {
    const main = tauriConfig.app.windows[0];
    expect(main.decorations).toBe(false);
    expect(main.titleBarStyle).toBeUndefined();
  });

  it("grants the window permissions required by the custom titlebar", () => {
    for (const permission of [
      "core:window:allow-minimize",
      "core:window:allow-toggle-maximize",
      "core:window:allow-close",
      "core:window:allow-start-dragging",
    ]) {
      expect(capabilities.permissions).toContain(permission);
    }
  });
});
