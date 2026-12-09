import { describe, expect, it } from "vitest";
import {
  API_PRESETS,
  NATIVE_PROTOCOL,
  OAUTH_PRESETS,
  OAUTH_PROTOCOL,
  isNativeProtocol,
} from "./provider-presets";

describe("provider presets", () => {
  it("keeps the native providers on pi's own IDs and env vars", () => {
    const native = API_PRESETS.filter((preset) => preset.kind === "native");
    expect(native).toHaveLength(11);
    for (const preset of native) {
      expect(preset.protocol).toBe(NATIVE_PROTOCOL);
      expect(preset.baseUrl).toBe("");
      expect(preset.envVar).toBeTruthy();
      expect(preset.showAdvanced).toBe(false);
      expect(preset.needsKey).toBe(true);
    }
  });

  it("fixes the Ollama endpoints", () => {
    const cloud = API_PRESETS.find((preset) => preset.id === "ollama-cloud");
    const local = API_PRESETS.find((preset) => preset.id === "ollama");
    expect(cloud?.baseUrl).toBe("https://ollama.com/v1");
    expect(cloud?.needsKey).toBe(true);
    expect(local?.baseUrl).toBe("http://127.0.0.1:11434/v1");
    expect(local?.needsKey).toBe(false);
  });

  it("makes custom the only advanced form", () => {
    const advanced = API_PRESETS.filter((preset) => preset.showAdvanced);
    expect(advanced.map((preset) => preset.id)).toEqual(["custom"]);
  });

  it("exposes the five OAuth providers", () => {
    expect(OAUTH_PRESETS.map((preset) => preset.id)).toEqual([
      "openai",
      "openai-codex",
      "github-copilot",
      "kimi-coding",
      "xai",
    ]);
    for (const preset of OAUTH_PRESETS) {
      expect(preset.protocol).toBe(OAUTH_PROTOCOL);
      expect(preset.needsKey).toBe(false);
    }
    expect(isNativeProtocol(NATIVE_PROTOCOL)).toBe(true);
    expect(isNativeProtocol(OAUTH_PROTOCOL)).toBe(true);
    expect(isNativeProtocol("openai-completions")).toBe(false);
  });
});
