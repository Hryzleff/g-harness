import type { ApiProtocol } from "./types";

export type PresetKind = "native" | "oauth" | "ollama" | "ollama-cloud" | "custom";

export type ProviderPreset = {
  id: string;
  label: string;
  kind: PresetKind;
  protocol: ApiProtocol;
  baseUrl: string;
  envVar?: string;
  needsKey: boolean;
  showAdvanced: boolean;
};

export const NATIVE_PROTOCOL: ApiProtocol = "pi-native";
export const OAUTH_PROTOCOL: ApiProtocol = "pi-oauth";

export const API_PRESETS: ProviderPreset[] = [
  { id: "openai", label: "OpenAI", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "OPENAI_API_KEY", needsKey: true, showAdvanced: false },
  { id: "anthropic", label: "Anthropic", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "ANTHROPIC_API_KEY", needsKey: true, showAdvanced: false },
  { id: "google", label: "Google Gemini", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "GEMINI_API_KEY", needsKey: true, showAdvanced: false },
  { id: "openrouter", label: "OpenRouter", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "OPENROUTER_API_KEY", needsKey: true, showAdvanced: false },
  { id: "deepseek", label: "DeepSeek", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "DEEPSEEK_API_KEY", needsKey: true, showAdvanced: false },
  { id: "mistral", label: "Mistral", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "MISTRAL_API_KEY", needsKey: true, showAdvanced: false },
  { id: "groq", label: "Groq", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "GROQ_API_KEY", needsKey: true, showAdvanced: false },
  { id: "xai", label: "xAI", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "XAI_API_KEY", needsKey: true, showAdvanced: false },
  { id: "zai", label: "Z.AI Coding Plan", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "ZAI_API_KEY", needsKey: true, showAdvanced: false },
  { id: "kimi-coding", label: "Kimi For Coding", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "KIMI_API_KEY", needsKey: true, showAdvanced: false },
  { id: "qwen-token-plan-individual", label: "Qwen Token Plan", kind: "native", protocol: NATIVE_PROTOCOL, baseUrl: "", envVar: "QWEN_TOKEN_PLAN_INDIVIDUAL_API_KEY", needsKey: true, showAdvanced: false },
  { id: "ollama-cloud", label: "Ollama Cloud", kind: "ollama-cloud", protocol: "openai-completions", baseUrl: "https://ollama.com/v1", needsKey: true, showAdvanced: false },
  { id: "ollama", label: "Local Ollama", kind: "ollama", protocol: "openai-completions", baseUrl: "http://127.0.0.1:11434/v1", needsKey: false, showAdvanced: false },
  { id: "custom", label: "Custom / corporate gateway", kind: "custom", protocol: "openai-completions", baseUrl: "", needsKey: true, showAdvanced: true },
];

export const OAUTH_PRESETS: ProviderPreset[] = [
  { id: "openai", label: "ChatGPT plan", kind: "oauth", protocol: OAUTH_PROTOCOL, baseUrl: "", needsKey: false, showAdvanced: false },
  { id: "openai-codex", label: "OpenAI Codex", kind: "oauth", protocol: OAUTH_PROTOCOL, baseUrl: "", needsKey: false, showAdvanced: false },
  { id: "github-copilot", label: "GitHub Copilot", kind: "oauth", protocol: OAUTH_PROTOCOL, baseUrl: "", needsKey: false, showAdvanced: false },
  { id: "kimi-coding", label: "Kimi Code", kind: "oauth", protocol: OAUTH_PROTOCOL, baseUrl: "", needsKey: false, showAdvanced: false },
  { id: "xai", label: "SuperGrok / X Premium", kind: "oauth", protocol: OAUTH_PROTOCOL, baseUrl: "", needsKey: false, showAdvanced: false },
];

export function presetOf(id: string): ProviderPreset | undefined {
  return [...API_PRESETS, ...OAUTH_PRESETS].find((preset) => preset.id === id);
}

export function isNativeProtocol(protocol: string): boolean {
  return protocol === NATIVE_PROTOCOL || protocol === OAUTH_PROTOCOL;
}
