import type { ModelConnection } from "./types";

export type ModelWindowSource = "override" | "provider" | "default";

export type ModelWindow = {
  tokens: number | null;
  source: ModelWindowSource;
};

/** Short, honest token count. The fallback window is never passed in here. */
export function formatModelWindow(tokens?: number | null): string {
  if (tokens == null || !Number.isFinite(tokens) || tokens <= 0) return "—";
  if (tokens >= 1_000_000) {
    return `${Math.round((tokens / 1_000_000) * 10) / 10}M`;
  }
  if (tokens >= 1_000) {
    return `${Math.round((tokens / 1_000) * 10) / 10}k`;
  }
  return String(Math.round(tokens));
}

/**
 * The window a model row may show. A missing provider value is labelled
 * `default`: pi will still use 128k internally, but the UI must not claim it as
 * provider data.
 */
export function modelWindow(
  connection: ModelConnection,
  modelId: string,
): ModelWindow {
  if (connection.contextWindow && connection.contextWindow > 0) {
    return { tokens: connection.contextWindow, source: "override" };
  }
  const reported = connection.modelMetadata?.[modelId]?.contextWindow;
  if (reported && reported > 0) {
    return { tokens: reported, source: "provider" };
  }
  return { tokens: null, source: "default" };
}
