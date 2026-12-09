import { describe, expect, it } from "vitest";
import { formatModelWindow, modelWindow } from "./model-metadata";
import type { ModelConnection } from "./types";

function connection(overrides: Partial<ModelConnection> = {}): ModelConnection {
  return {
    id: "conn-1",
    name: "Local",
    provider: "ollama",
    protocol: "openai-completions",
    baseUrl: "http://127.0.0.1:11434/v1",
    apiKey: "",
    apiKeySet: false,
    models: ["deepseek-v41"],
    defaultModelId: "deepseek-v41",
    contextWindow: null,
    modelMetadata: {},
    createdAt: "2026-12-10T00:00:00Z",
    updatedAt: "2026-12-10T00:00:00Z",
    ...overrides,
  };
}

describe("formatModelWindow", () => {
  it("formats millions, thousands and the empty state", () => {
    expect(formatModelWindow(1_048_576)).toBe("1M");
    expect(formatModelWindow(200_000)).toBe("200k");
    expect(formatModelWindow(128_000)).toBe("128k");
    expect(formatModelWindow(65_536)).toBe("65.5k");
    expect(formatModelWindow(null)).toBe("—");
  });
});

describe("modelWindow", () => {
  it("labels the 128k fallback as a default, not a provider window", () => {
    expect(modelWindow(connection(), "deepseek-v41")).toEqual({
      tokens: null,
      source: "default",
    });
  });

  it("prefers a manual override", () => {
    expect(
      modelWindow(
        connection({
          contextWindow: 1_000_000,
          modelMetadata: {
            "deepseek-v41": { contextWindow: 200_000, source: "ollama-api-show" },
          },
        }),
        "deepseek-v41",
      ),
    ).toEqual({ tokens: 1_000_000, source: "override" });
  });

  it("uses the provider window when there is no override", () => {
    expect(
      modelWindow(
        connection({
          modelMetadata: {
            "deepseek-v41": {
              contextWindow: 1_048_576,
              source: "ollama-api-show",
              fetchedAt: "2026-12-10T00:00:00Z",
            },
          },
        }),
        "deepseek-v41",
      ),
    ).toEqual({ tokens: 1_048_576, source: "provider" });
  });
});
