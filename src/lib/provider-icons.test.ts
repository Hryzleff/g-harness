import { describe, expect, it } from "vitest";
import {
  PROVIDER_ICON_IDS,
  resolveProviderIcon,
} from "@/components/brand/provider-icons";

describe("resolveProviderIcon", () => {
  it("maps every preset to its provider mark", () => {
    const cases: Array<[string, string]> = [
      ["openai", "openai"],
      ["openai-codex", "openai"],
      ["anthropic", "anthropic"],
      ["google", "google"],
      ["google-gemini-cli", "google"],
      ["ollama", "ollama"],
      ["ollama-cloud", "ollama"],
      ["deepseek", "deepseek"],
      ["mistral", "mistral"],
      ["groq", "groq"],
      ["xai", "xai"],
      ["openrouter", "openrouter"],
      ["github-copilot", "github-copilot"],
      ["kimi-coding", "kimi"],
      ["qwen-token-plan-individual", "qwen"],
      ["minimax", "minimax"],
      ["zai", "zai"],
      ["custom", "custom"],
    ];
    for (const [provider, icon] of cases) {
      expect(resolveProviderIcon(provider)).toBe(icon);
    }
  });

  it("refines a generic provider with the connection name", () => {
    expect(resolveProviderIcon("custom", "Ollama Cloud")).toBe("ollama");
    expect(resolveProviderIcon("custom", "Z.AI Coding Plan")).toBe("zai");
    expect(resolveProviderIcon("custom", "Kimi For Coding")).toBe("kimi");
    expect(resolveProviderIcon("custom", "Loopback E2E")).toBe("custom");
    expect(resolveProviderIcon("")).toBe("custom");
  });

  it("is case and whitespace insensitive", () => {
    expect(resolveProviderIcon("  OpenRouter ")).toBe("openrouter");
    expect(resolveProviderIcon("DEEPSEEK")).toBe("deepseek");
  });
});

describe("PROVIDER_ICON_IDS", () => {
  it("covers the required providers exactly once", () => {
    const required = [
      "openai",
      "anthropic",
      "google",
      "ollama",
      "deepseek",
      "mistral",
      "groq",
      "xai",
      "openrouter",
      "github-copilot",
      "kimi",
      "qwen",
      "minimax",
      "zai",
      "custom",
    ];
    expect(new Set(PROVIDER_ICON_IDS)).toEqual(new Set(required));
  });
});
