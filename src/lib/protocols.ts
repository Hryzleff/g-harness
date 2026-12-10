import { t, type Locale } from "./i18n";
import type { ApiProtocol } from "./types";

export type ProtocolMeta = {
  id: ApiProtocol;
  label: string;
  short: string;
  transport: string;
  description: string;
  tone: string;
};

export const PROTOCOLS: ProtocolMeta[] = [
  {
    id: "openai-completions",
    label: "OpenAI Chat Completions",
    short: "Chat",
    transport: "OpenAI · /chat/completions",
    get description() {
      return t("protocols.openaiCompletions.description");
    },
    tone: "text-primary",
  },
  {
    id: "openai-responses",
    label: "OpenAI Responses",
    short: "Responses",
    transport: "OpenAI · /responses",
    get description() {
      return t("protocols.openaiResponses.description");
    },
    tone: "text-info",
  },
  {
    id: "anthropic-messages",
    label: "Anthropic Messages",
    short: "Anthropic",
    transport: "Anthropic · /v1/messages",
    get description() {
      return t("protocols.anthropicMessages.description");
    },
    tone: "text-warning",
  },
  {
    id: "google-generative-ai",
    label: "Google Gemini",
    short: "Gemini",
    transport: "Google · generateContent",
    get description() {
      return t("protocols.googleGemini.description");
    },
    tone: "text-success",
  },
];

export function protocolMeta(id?: string | null): ProtocolMeta {
  return PROTOCOLS.find((protocol) => protocol.id === id) ?? PROTOCOLS[0];
}

export function protocolDescription(id?: string | null, locale?: Locale): string {
  const protocol = protocolMeta(id);
  switch (protocol.id) {
    case "openai-responses":
      return t("protocols.openaiResponses.description", undefined, locale);
    case "anthropic-messages":
      return t("protocols.anthropicMessages.description", undefined, locale);
    case "google-generative-ai":
      return t("protocols.googleGemini.description", undefined, locale);
    default:
      return t("protocols.openaiCompletions.description", undefined, locale);
  }
}

export function protocolShort(id?: string | null): string {
  return protocolMeta(id).short;
}
