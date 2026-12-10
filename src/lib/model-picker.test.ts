import { describe, expect, it } from "vitest";
import {
  isActiveModel,
  modelGroups,
  modelOption,
  modelWindowLabel,
  recentModelOptions,
  shortModelName,
} from "./model-picker";
import type { ModelConnection, Session } from "./types";

function connection(overrides: Partial<ModelConnection> = {}): ModelConnection {
  return {
    id: "conn-1",
    name: "Local Ollama",
    provider: "ollama",
    protocol: "openai-completions",
    baseUrl: "http://127.0.0.1:11434/v1",
    apiKey: "",
    apiKeySet: false,
    models: ["deepseek-v3.2", "gpt-5.2-codex"],
    defaultModelId: "deepseek-v3.2",
    contextWindow: null,
    modelMetadata: {},
    createdAt: "2026-12-10T00:00:00Z",
    updatedAt: "2026-12-10T00:00:00Z",
    ...overrides,
  };
}

function session(overrides: Partial<Session> = {}): Session {
  return {
    id: "s1",
    title: "Chat",
    connectionId: "conn-1",
    modelId: "deepseek-v3.2",
    thinkingLevel: "medium",
    executionMode: "smart",
    pinned: false,
    preview: "",
    mcpIds: [],
    projectId: null,
    messageCount: 0,
    createdAt: "2026-12-10T00:00:00Z",
    updatedAt: "2026-12-10T00:00:00Z",
    ...overrides,
  };
}

describe("isActiveModel", () => {
  it("accepts only the exact connection/model pair", () => {
    const active = { connectionId: "conn-1", modelId: "deepseek-v3.2" };
    expect(isActiveModel(active, active)).toBe(true);
    // The bug: a second connection serving the same model id wore the check mark.
    expect(
      isActiveModel({ connectionId: "conn-2", modelId: "deepseek-v3.2" }, active),
    ).toBe(false);
    expect(isActiveModel({ connectionId: "conn-1", modelId: "gpt-5.2-codex" }, active)).toBe(
      false,
    );
    expect(isActiveModel(null, active)).toBe(false);
    expect(isActiveModel(active, null)).toBe(false);
  });
});

describe("modelOption", () => {
  it("carries the provider mark (never guessed per model id), real window and capabilities", () => {
    const target = connection({
      name: "Corp gateway",
      provider: "custom",
      contextWindow: 1_000_000,
      modelMetadata: {
        "deepseek-v3.2": { reasoning: true, vision: false, contextWindow: 256_000 },
      },
    });
    const option = modelOption(target, "deepseek-v3.2", {
      connectionId: "conn-1",
      modelId: "deepseek-v3.2",
    });
    expect(option).toMatchObject({
      connectionName: "Corp gateway",
      provider: "custom",
      providerIconId: "custom",
      iconId: "custom",
      windowLabel: "1M",
      windowSource: "override",
      reasoning: true,
      vision: false,
      isDefault: true,
      isActive: true,
    });

    const ollamaOption = modelOption(
      connection({ name: "Ollama Cloud", provider: "ollama-cloud" }),
      "deepseek-v3.2",
      null,
    );
    expect(ollamaOption.providerIconId).toBe("ollama");
    expect(ollamaOption.iconId).toBe("ollama");
  });

  it("never claims a window the provider did not report", () => {
    expect(modelWindowLabel(connection(), "unknown-model")).toBe("—");
    expect(
      modelWindowLabel(
        connection({
          modelMetadata: { "deepseek-v3.2": { contextWindow: 256_000 } },
        }),
        "deepseek-v3.2",
      ),
    ).toBe("256k");
  });

  it("marks exactly one row active across all connections", () => {
    const a = connection({ id: "conn-1" });
    const b = connection({ id: "conn-2", name: "Cloud", provider: "deepseek" });
    const groups = modelGroups([a, b], "", { connectionId: "conn-2", modelId: "deepseek-v3.2" });
    const active = groups.flatMap((group) => group.models).filter((row) => row.isActive);
    expect(active).toHaveLength(1);
    expect(active[0]).toMatchObject({ connectionId: "conn-2", modelId: "deepseek-v3.2" });
  });
});

describe("modelGroups", () => {
  it("filters by model id and by connection name and drops empty groups", () => {
    const a = connection();
    const b = connection({ id: "conn-2", name: "Cloud", provider: "deepseek", models: ["claude-sonnet-4.5"] });
    expect(modelGroups([a, b], "gpt", null).map((group) => group.connectionId)).toEqual([
      "conn-1",
    ]);
    expect(modelGroups([a, b], "cloud", null).map((group) => group.connectionId)).toEqual([
      "conn-2",
    ]);
    expect(modelGroups([a, b], "nothing", null)).toEqual([]);
  });
});

describe("recentModelOptions", () => {
  it("keeps distinct pairs, newest first, and skips models that vanished", () => {
    const connections = [connection(), connection({ id: "conn-2", name: "Cloud", provider: "openai" })];
    const options = recentModelOptions(
      connections,
      [
        session({ id: "s1", connectionId: "conn-1", modelId: "deepseek-v3.2" }),
        session({ id: "s2", connectionId: "conn-1", modelId: "deepseek-v3.2" }),
        session({ id: "s3", connectionId: "conn-2", modelId: "gone-model" }),
        session({ id: "s4", connectionId: "conn-2", modelId: "gpt-5.2-codex" }),
        session({ id: "s5", connectionId: "", modelId: "" }),
      ],
      { connectionId: "conn-1", modelId: "deepseek-v3.2" },
    );
    expect(options.map((option) => [option.connectionId, option.modelId, option.isActive])).toEqual([
      ["conn-1", "deepseek-v3.2", true],
      ["conn-2", "gpt-5.2-codex", false],
    ]);
  });
});

describe("shortModelName", () => {
  it("keeps the name readable and never returns an empty label", () => {
    expect(shortModelName("openai/gpt-5.2-codex")).toBe("gpt-5.2-codex");
    expect(shortModelName("deepseek-v3.2")).toBe("deepseek-v3.2");
    expect(shortModelName("  ")).toBe("—");
  });
});
