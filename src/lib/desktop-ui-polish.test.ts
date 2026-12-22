import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

function readJson<T>(relative: string): T {
  return JSON.parse(readFileSync(fileURLToPath(new URL(relative, import.meta.url)), "utf8")) as T;
}

const tauriConfig = readJson<{
  app: { windows: Array<Record<string, unknown>>; security?: { csp?: string } };
  bundle: { createUpdaterArtifacts?: boolean };
  plugins?: {
    updater?: {
      pubkey?: string;
      endpoints?: string[];
      windows?: { installMode?: string };
    };
  };
}>("../../src-tauri/tauri.conf.json");

const tauriMacConfig = readJson<{
  app: { windows: Array<Record<string, unknown>> };
}>("../../src-tauri/tauri.macos.conf.json");

const capabilities = readJson<{
  permissions: string[];
}>("../../src-tauri/capabilities/default.json");

describe("platform desktop window configuration", () => {
  it("disables native window decorations in base tauri.conf.json for Windows/Linux", () => {
    const main = tauriConfig.app.windows[0];
    expect(main.decorations).toBe(false);
    expect(main.titleBarStyle).toBeUndefined();
  });

  it("enables native Overlay traffic lights on macOS while keeping window geometry in sync", () => {
    const base = tauriConfig.app.windows[0];
    const mac = tauriMacConfig.app.windows[0];
    expect(mac.decorations).toBe(true);
    expect(mac.titleBarStyle).toBe("Overlay");
    expect(mac.hiddenTitle).toBe(true);
    expect(mac.trafficLightPosition).toEqual({ x: 14, y: 18 });
    // JSON Merge Patch replaces arrays, so macOS window geometry must stay aligned with base.
    for (const key of ["label", "title", "width", "height", "minWidth", "minHeight", "backgroundColor"]) {
      expect(mac[key]).toBe(base[key]);
    }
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

  it("configures signed in-app auto-updater targeting GitHub Releases latest.json", () => {
    expect(tauriConfig.bundle.createUpdaterArtifacts).toBe(true);
    const updater = tauriConfig.plugins?.updater;
    expect(updater?.pubkey).toBeTypeOf("string");
    expect((updater?.pubkey ?? "").trim().length).toBeGreaterThan(40);
    expect(updater?.endpoints).toContain(
      "https://github.com/Hryzleff/g-harness/releases/latest/download/latest.json",
    );
    expect(updater?.windows?.installMode).toBe("passive");
  });

  it("allows loopback and web frames in Tauri CSP for the built-in Preview pane", () => {
    const csp = tauriConfig.app.security?.csp ?? "";
    expect(csp).toContain("frame-src");
    expect(csp).toContain("http://127.0.0.1:*");
    expect(csp).toContain("http://localhost:*");
    expect(csp).toContain("https:");
  });
});
