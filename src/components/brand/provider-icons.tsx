import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * Monochrome provider and model-family marks.
 *
 * They are drawn on a 16×16 grid with `currentColor`, so one mark reads
 * correctly on Ink & Paper and on Graphite & Bone: no baked brand colours, no
 * per-theme variants. The shapes are deliberately our own geometric
 * abbreviations of each provider — recognisable at 14–16 px next to a label,
 * never a redrawn wordmark that would need licensing.
 */
export type ProviderIconId =
  | "openai"
  | "anthropic"
  | "google"
  | "ollama"
  | "deepseek"
  | "mistral"
  | "groq"
  | "xai"
  | "openrouter"
  | "github-copilot"
  | "kimi"
  | "qwen"
  | "minimax"
  | "zai"
  | "custom";

type IconProps = { className?: string };

function Glyph({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <svg
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.4}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={cn("size-4 shrink-0", className)}
    >
      {children}
    </svg>
  );
}

const GLYPHS: Record<ProviderIconId, (props: IconProps) => ReactNode> = {
  openai: ({ className }) => (
    <Glyph className={className}>
      <path d="M8 1.9 13.1 4.8v5.8L8 13.5 2.9 10.6V4.8z" />
      <circle cx="8" cy="7.7" r="2.1" />
    </Glyph>
  ),
  anthropic: ({ className }) => (
    <Glyph className={className}>
      <path d="M3.6 12.6 7.4 3.4h1.2l3.8 9.2" />
      <path d="M5.5 9.4h5" />
    </Glyph>
  ),
  google: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M8 1.8c.7 3.2 1.9 4.4 5.1 5.1-3.2.7-4.4 1.9-5.1 5.1-.7-3.2-1.9-4.4-5.1-5.1 3.2-.7 4.4-1.9 5.1-5.1z"
        fill="currentColor"
        stroke="none"
      />
      <circle cx="12.6" cy="3.4" r="1.1" fill="currentColor" stroke="none" />
    </Glyph>
  ),
  ollama: ({ className }) => (
    <Glyph className={className}>
      <path d="M3.2 8a4.8 4.8 0 0 1 9.6 0 4.8 4.8 0 0 1-9.6 0z" />
      <circle cx="6.4" cy="7.2" r=".85" fill="currentColor" stroke="none" />
      <circle cx="9.6" cy="7.2" r=".85" fill="currentColor" stroke="none" />
      <path d="M6.6 10.1h2.8" />
    </Glyph>
  ),
  deepseek: ({ className }) => (
    <Glyph className={className}>
      <path d="M1.9 9.8c2 0 3.6-.7 4.7-2.1 1.1-1.4 2.4-2.2 4.1-2.2 1.6 0 2.8.8 3.4 2.1" />
      <path d="M11.2 5.3 13.4 5l-.4 2.2" />
      <circle cx="4.6" cy="11.4" r="1.1" />
    </Glyph>
  ),
  mistral: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M1.9 12.2V3.8h2.6v2.6h1.6V3.8h3.8v2.6h1.6V3.8h2.6v8.4h-2.6V9.6H9.9v2.6H6.1V9.6H4.5v2.6z"
        fill="currentColor"
        stroke="none"
      />
    </Glyph>
  ),
  groq: ({ className }) => (
    <Glyph className={className}>
      <path d="M9.2 1.9 3.5 9.1h3.1l-.5 5 5.9-7.4H8.8z" fill="currentColor" stroke="none" />
    </Glyph>
  ),
  xai: ({ className }) => (
    <Glyph className={className}>
      <path d="M2.6 2.8h2.6l8.2 10.4H10.8z" fill="currentColor" stroke="none" />
      <path d="M12.6 2.8h1.9L9.9 8.3" />
      <path d="M3.4 13.2 6.6 9" opacity=".55" />
    </Glyph>
  ),
  openrouter: ({ className }) => (
    <Glyph className={className}>
      <path d="M1.9 4.6h2.7l3.9 6.8h3.7" />
      <path d="M10.4 9.5 13 11.4l-2.6 1.9" />
      <path d="M1.9 11.4h2.7l1.9-3.3" />
      <path d="M10.4 2.7 13 4.6l-2.6 1.9" />
    </Glyph>
  ),
  "github-copilot": ({ className }) => (
    <Glyph className={className}>
      <rect x="2.9" y="3.4" width="10.2" height="9.2" rx="3.2" />
      <path d="M5.6 8.2h4.8" />
      <path d="M5.6 10.4h1.8M8.6 10.4h1.8" opacity=".6" />
    </Glyph>
  ),
  kimi: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M10.3 2.6a5.5 5.5 0 1 0 3 9.8 4.4 4.4 0 0 1-3-9.8z"
        fill="currentColor"
        stroke="none"
      />
    </Glyph>
  ),
  qwen: ({ className }) => (
    <Glyph className={className}>
      <circle cx="7.4" cy="7.4" r="4.9" />
      <path d="M10.3 10.3 13.6 13.6" />
    </Glyph>
  ),
  minimax: ({ className }) => (
    <Glyph className={className}>
      <path d="M2.6 6.6 8 3.2l5.4 3.4" />
      <path d="M2.6 12.8 8 9.4l5.4 3.4" />
      <path d="M8 8.6v1.6" opacity=".5" />
    </Glyph>
  ),
  zai: ({ className }) => (
    <Glyph className={className}>
      <rect x="2.5" y="2.5" width="11" height="11" rx="3.2" />
      <path d="M5.6 5.6h4.8L5.6 10.4h4.8" />
    </Glyph>
  ),
  custom: ({ className }) => (
    <Glyph className={className}>
      <path d="M2.6 4.9h10.8M2.6 11.1h10.8" />
      <circle cx="6.2" cy="4.9" r="1.7" fill="currentColor" stroke="none" />
      <circle cx="9.8" cy="11.1" r="1.7" fill="currentColor" stroke="none" />
    </Glyph>
  ),
};

export function ProviderIcon({
  id,
  className,
}: {
  id: ProviderIconId;
  className?: string;
}) {
  return <>{GLYPHS[id]({ className })}</>;
}

/**
 * Providers pi can report, plus the labels the connection editor writes. The
 * first match wins, so the longer ids (`ollama-cloud`, `kimi-coding`,
 * `qwen-token-plan-individual`) are tested before their prefixes.
 */
const PROVIDER_IDS: Array<{ id: ProviderIconId; match: string[] }> = [
  { id: "ollama", match: ["ollama"] },
  { id: "openrouter", match: ["openrouter"] },
  { id: "openai", match: ["openai", "chatgpt", "codex"] },
  { id: "anthropic", match: ["anthropic", "claude"] },
  { id: "google", match: ["google", "gemini", "vertex", "gemma"] },
  { id: "deepseek", match: ["deepseek"] },
  { id: "mistral", match: ["mistral", "mixtral", "codestral", "magistral"] },
  { id: "groq", match: ["groq"] },
  { id: "xai", match: ["xai", "grok"] },
  { id: "github-copilot", match: ["github", "copilot"] },
  { id: "kimi", match: ["kimi", "moonshot"] },
  { id: "qwen", match: ["qwen", "dashscope", "alibaba"] },
  { id: "minimax", match: ["minimax"] },
  { id: "zai", match: ["zai", "z-ai", "zhipu", "glm", "z.ai"] },
  { id: "custom", match: ["custom", "gateway", "openai-completions", "local"] },
];

function normalize(value: string): string {
  return value.trim().toLowerCase();
}

/**
 * Resolves a mark for a connection. The provider id is authoritative; the
 * user-facing name only refines a generic provider, so a connection named
 * "Ollama Cloud" on the `custom` preset still wears the Ollama mark.
 */
export function resolveProviderIcon(provider: string, label?: string | null): ProviderIconId {
  const providerKey = normalize(provider);
  const labelKey = normalize(label ?? "");
  const fromProvider = PROVIDER_IDS.find((entry) =>
    entry.match.some((needle) => providerKey.includes(needle)),
  );
  // A generic provider (`custom`, a corporate gateway) says nothing about the
  // vendor, so the connection name is the only hint that "Ollama Cloud" is
  // local Ollama; a specific provider id always wins over the name.
  if (fromProvider && fromProvider.id !== "custom") return fromProvider.id;
  if (labelKey) {
    const fromLabel = PROVIDER_IDS.find(
      (entry) => entry.id !== "custom" && entry.match.some((needle) => labelKey.includes(needle)),
    );
    if (fromLabel) return fromLabel.id;
  }
  return "custom";
}

/**
 * The family of a model id — the mark a row wears next to the provider's own.
 * `null` means "no family mark": the row then shows the provider mark alone.
 */
const MODEL_FAMILIES: Array<{ id: ProviderIconId; match: RegExp }> = [
  { id: "openai", match: /^(gpt|o[1-9]|chatgpt|codex)/ },
  { id: "anthropic", match: /^claude/ },
  { id: "google", match: /^(gemini|gemma|palm)/ },
  { id: "deepseek", match: /^deepseek/ },
  { id: "zai", match: /^(glm|zai|z-ai)/ },
  { id: "kimi", match: /^(kimi|moonshot)/ },
  { id: "qwen", match: /^qwen/ },
  { id: "minimax", match: /^(minimax|abab)/ },
  { id: "mistral", match: /^(mistral|mixtral|codestral|magistral|pixtral|devstral)/ },
  { id: "groq", match: /^(groq|llama-3\.3-groq)/ },
  { id: "xai", match: /^grok/ },
  { id: "ollama", match: /^(llama|phi)/ },
];

export function resolveModelFamilyIcon(modelId: string): ProviderIconId | null {
  const key = normalize(modelId.replace(/^[^/]*\//, ""));
  if (!key) return null;
  for (const family of MODEL_FAMILIES) {
    if (family.match.test(key)) return family.id;
  }
  return null;
}

/** The mark a model row shows: its family when known, otherwise its provider. */
export function resolveModelRowIcon(
  provider: string,
  connectionName: string,
  modelId: string,
): ProviderIconId {
  return resolveModelFamilyIcon(modelId) ?? resolveProviderIcon(provider, connectionName);
}

export const PROVIDER_ICON_IDS: ProviderIconId[] = PROVIDER_IDS.map((entry) => entry.id);
