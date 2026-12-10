import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * Monochrome provider marks.
 *
 * Drawn on a 24×24 grid with `currentColor` so every mark adapts cleanly to
 * Ink & Paper and Graphite & Bone. Icons belong strictly to the connection's
 * provider (never guessed per model id).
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
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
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
  // OpenAI — six-petal interlocking knot silhouette
  openai: ({ className }) => (
    <Glyph className={className}>
      <path d="M12 2.8a4.2 4.2 0 0 1 3.9 2.6 4.2 4.2 0 0 1 3.7 5.8 4.2 4.2 0 0 1-1.9 5.6 4.2 4.2 0 0 1-5.7 4.4 4.2 4.2 0 0 1-5.9-2.2 4.2 4.2 0 0 1-1.7-6.1A4.2 4.2 0 0 1 6.3 7 4.2 4.2 0 0 1 12 2.8Z" />
      <path d="M9.4 9.5 12 8l2.6 1.5v3L12 14l-2.6-1.5v-3Z" />
      <path d="M12 8V4.2M14.6 9.5l3.2-1.8M14.6 12.5l3.2 1.8M12 14v3.8M9.4 12.5l-3.2 1.8M9.4 9.5 6.2 7.7" />
    </Glyph>
  ),
  // Anthropic / Claude — radiating starburst spark
  anthropic: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M12 2.2v6.6M12 15.2v6.6M2.2 12h6.6M15.2 12h6.6M4.9 4.9l4.8 4.8M14.3 14.3l4.8 4.8M19.1 4.9l-4.8 4.8M9.7 14.3l-4.8 4.8M8.1 3.2l2.5 5.8M13.4 15l2.5 5.8M3.2 15.9l5.8-2.5M15 10.6l5.8-2.5"
        strokeWidth={2}
      />
      <circle cx="12" cy="12" r="2.1" fill="currentColor" stroke="none" />
    </Glyph>
  ),
  // Google / Gemini — four-point star with companion sparkle
  google: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M11 2.4c1 4.8 2.8 6.6 7.6 7.6-4.8 1-6.6 2.8-7.6 7.6-1-4.8-2.8-6.6-7.6-7.6 4.8-1 6.6-2.8 7.6-7.6Z"
        fill="currentColor"
        stroke="none"
      />
      <path
        d="M18.6 3.2c.4 1.6 1 2.2 2.6 2.6-1.6.4-2.2 1-2.6 2.6-.4-1.6-1-2.2-2.6-2.6 1.6-.4 2.2-1 2.6-2.6Z"
        fill="currentColor"
        stroke="none"
      />
    </Glyph>
  ),
  // Ollama — llama head silhouette with tall ears, eyes, and snout
  ollama: ({ className }) => (
    <Glyph className={className}>
      <path d="M7.6 8.4V4.5c0-1.1.7-1.9 1.6-1.9s1.6.8 1.6 1.9v2.3c.8-.2 1.6-.2 2.4 0V4.5c0-1.1.7-1.9 1.6-1.9s1.6.8 1.6 1.9v3.9c1.5 1.1 2.4 2.9 2.4 4.9 0 3.7-3 6.7-6.8 6.7s-6.8-3-6.8-6.7c0-2 .9-3.8 2.4-4.9Z" />
      <circle cx="9.6" cy="12.2" r="1.05" fill="currentColor" stroke="none" />
      <circle cx="14.4" cy="12.2" r="1.05" fill="currentColor" stroke="none" />
      <path d="M10.4 15.2c.5.6 1.1.9 1.6.9s1.1-.3 1.6-.9" />
      <circle cx="12" cy="14.1" r=".7" fill="currentColor" stroke="none" />
    </Glyph>
  ),
  // DeepSeek — whale silhouette
  deepseek: ({ className }) => (
    <Glyph className={className}>
      <path d="M3.2 14.5c1.8 3.2 5.4 4.8 9.4 4.5 4.4-.3 7.6-3.2 8.2-7.1.3-1.9-.6-3.8-2.2-4.6-1.4-.7-3-.2-4.1.9-.8.8-1.8 1.4-3.1 1.4-1.5 0-2.6-.8-3.6-2.1L6.2 5.4c-.9 1.2-1.4 2.6-1.2 4 .2 1.1.8 2.1 1.6 2.9-1.1.5-2.3.5-3.4.2Z" />
      <circle cx="15.8" cy="12.2" r="1.05" fill="currentColor" stroke="none" />
    </Glyph>
  ),
  // Mistral — stepped block M
  mistral: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M3 18.5v-13h3.6v3.6h2.7V5.5h5.4v3.6h2.7V5.5H21v13h-3.6v-4.2h-2.7v4.2H9.3v-4.2H6.6v4.2Z"
        fill="currentColor"
        stroke="none"
      />
    </Glyph>
  ),
  // Groq — fast lightning mark
  groq: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M13.8 2.6 5.2 13.6h5l-.8 7.8 9.2-11.2h-5Z"
        fill="currentColor"
        stroke="none"
      />
    </Glyph>
  ),
  // xAI — bold diagonal slash X
  xai: ({ className }) => (
    <Glyph className={className}>
      <path d="M4 4h3.9l12.1 16h-3.9Z" fill="currentColor" stroke="none" />
      <path d="M18.9 4H21l-6.8 8.3" />
      <path d="M5.1 20 9.8 13.8" opacity=".6" />
    </Glyph>
  ),
  // OpenRouter — split routing arrows
  openrouter: ({ className }) => (
    <Glyph className={className}>
      <path d="M3 7h4l5.8 10H19" />
      <path d="M15.8 14.1 19.6 17l-3.8 2.9" />
      <path d="M3 17h4l2.8-4.8" />
      <path d="M15.8 4.1 19.6 7l-3.8 2.9" />
    </Glyph>
  ),
  // GitHub Copilot — aviator visor mark
  "github-copilot": ({ className }) => (
    <Glyph className={className}>
      <path d="M4.5 11.2c0-3.7 3.1-6.2 7.5-6.2s7.5 2.5 7.5 6.2v4.3c0 1.9-1.5 3.5-3.5 3.5H8c-2 0-3.5-1.6-3.5-3.5v-4.3Z" />
      <path d="M8.5 11.8h2.6v3.4H8.5zM12.9 11.8h2.6v3.4h-2.6z" />
    </Glyph>
  ),
  // Kimi / Moonshot — crescent moon
  kimi: ({ className }) => (
    <Glyph className={className}>
      <path
        d="M15.5 3.8a8.2 8.2 0 1 0 4.5 14.7 6.6 6.6 0 0 1-4.5-14.7Z"
        fill="currentColor"
        stroke="none"
      />
    </Glyph>
  ),
  // Qwen — geometric Q ring with tail
  qwen: ({ className }) => (
    <Glyph className={className}>
      <circle cx="11.2" cy="11.2" r="7.2" />
      <path d="m15.6 15.6 4.8 4.8" />
    </Glyph>
  ),
  // MiniMax — stacked wave chevrons
  minimax: ({ className }) => (
    <Glyph className={className}>
      <path d="M4 10 12 4.8 20 10" />
      <path d="M4 19 12 13.8 20 19" />
      <path d="M12 12.2v2.4" opacity=".55" />
    </Glyph>
  ),
  // Z.AI / Zhipu — rounded tile with Z
  zai: ({ className }) => (
    <Glyph className={className}>
      <rect x="3.5" y="3.5" width="17" height="17" rx="4.5" />
      <path d="M8.4 8.4h7.2l-7.2 7.2h7.2" />
    </Glyph>
  ),
  // Custom / generic gateway — sliders
  custom: ({ className }) => (
    <Glyph className={className}>
      <path d="M4 7.5h16M4 16.5h16" />
      <circle cx="9.2" cy="7.5" r="2.4" fill="currentColor" stroke="none" />
      <circle cx="14.8" cy="16.5" r="2.4" fill="currentColor" stroke="none" />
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
 * Providers the runtime can report, plus the labels the connection editor writes.
 * First match wins, so longer ids (`ollama-cloud`, `kimi-coding`,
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
 * "Ollama Cloud" on the `custom` preset still wears the Ollama llama mark.
 */
export function resolveProviderIcon(provider: string, label?: string | null): ProviderIconId {
  const providerKey = normalize(provider);
  const labelKey = normalize(label ?? "");
  const fromProvider = PROVIDER_IDS.find((entry) =>
    entry.match.some((needle) => providerKey.includes(needle)),
  );
  if (fromProvider && fromProvider.id !== "custom") return fromProvider.id;
  if (labelKey) {
    const fromLabel = PROVIDER_IDS.find(
      (entry) => entry.id !== "custom" && entry.match.some((needle) => labelKey.includes(needle)),
    );
    if (fromLabel) return fromLabel.id;
  }
  return "custom";
}

export const PROVIDER_ICON_IDS: ProviderIconId[] = PROVIDER_IDS.map((entry) => entry.id);
