import { describe, expect, it } from "vitest";
import {
  PROVIDER_ICON_IDS,
  resolveModelFamilyIcon,
  resolveModelRowIcon,
  resolveProviderIcon,
} from "@/components/brand/provider-icons";

describe("resolveProviderIcon", () => {
  it("maps every preset pi can report to a mark", () => {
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
    // A generic gateway keeps the neutral mark: guessing a brand from an
    // arbitrary name would mislabel corporate endpoints.
    expect(resolveProviderIcon("custom", "Loopback E2E")).toBe("custom");
    expect(resolveProviderIcon("")).toBe("custom");
  });

  it("is case and whitespace insensitive", () => {
    expect(resolveProviderIcon("  OpenRouter ")).toBe("openrouter");
    expect(resolveProviderIcon("DEEPSEEK")).toBe("deepseek");
  });
});

describe("resolveModelFamilyIcon", () => {
  it("recognises the families shown in the picker", () => {
    const cases: Array<[string, string | null]> = [
      ["gpt-5.2-codex", "openai"],
      ["o4-mini", "openai"],
      ["claude-sonnet-4.5", "anthropic"],
      ["gemini-2.5-pro", "google"],
      ["gemma-3-27b", "google"],
      ["deepseek-v3.2", "deepseek"],
      ["glm-4.6", "zai"],
      ["kimi-k2", "kimi"],
      ["qwen2.5-coder:7b", "qwen"],
      ["minimax-m2", "minimax"],
      ["mistral-large-latest", "mistral"],
      ["grok-4", "xai"],
      ["llama3.3:70b", "ollama"],
      ["some-private-model", null],
    ];
    for (const [model, icon] of cases) {
      expect(resolveModelFamilyIcon(model)).toBe(icon);
    }
  });

  it("reads a vendor-prefixed id and falls back to the provider mark", () => {
    expect(resolveModelFamilyIcon("openai/gpt-5.1")).toBe("openai");
    expect(resolveModelRowIcon("custom", "Corp gateway", "gpt-5.1")).toBe("openai");
    expect(resolveModelRowIcon("custom", "Corp gateway", "internal-model")).toBe("custom");
    expect(resolveModelRowIcon("ollama", "Local", "internal-model")).toBe("ollama");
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
