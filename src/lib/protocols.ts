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
    description:
      "Классический OpenAI-совместимый протокол: Ollama, vLLM, локальные шлюзы и большинство прокси.",
    tone: "text-primary",
  },
  {
    id: "openai-responses",
    label: "OpenAI Responses",
    short: "Responses",
    transport: "OpenAI · /responses",
    description:
      "Нативный Responses API: reasoning-элементы, встроенные инструменты и серверное состояние ответа.",
    tone: "text-info",
  },
  {
    id: "anthropic-messages",
    label: "Anthropic Messages",
    short: "Anthropic",
    transport: "Anthropic · /v1/messages",
    description:
      "Нативный транспорт Claude с блоками thinking, prompt caching и строгими tool-схемами.",
    tone: "text-warning",
  },
  {
    id: "google-generative-ai",
    label: "Google Gemini",
    short: "Gemini",
    transport: "Google · generateContent",
    description:
      "Нативный Gemini API: system instruction, safety settings и мультимодальные части запроса.",
    tone: "text-success",
  },
];

export function protocolMeta(id?: string | null): ProtocolMeta {
  return PROTOCOLS.find((protocol) => protocol.id === id) ?? PROTOCOLS[0];
}

export function protocolShort(id?: string | null): string {
  return protocolMeta(id).short;
}
