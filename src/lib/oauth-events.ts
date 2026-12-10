import { t } from "./i18n";
import type { OAuthEvent } from "./types";

export type OAuthCardState = {
  provider: string;
  status: "idle" | "running" | "ready" | "error";
  url: string | null;
  userCode: string | null;
  message: string | null;
  log: string[];
};

export function emptyOAuthState(provider: string): OAuthCardState {
  return {
    provider,
    status: "idle",
    url: null,
    userCode: null,
    message: null,
    log: [],
  };
}

/**
 * Reduces one event for one card. An event for another provider is ignored so a
 * late finish cannot make a different account look connected.
 */
export function applyOAuthEvent(
  state: OAuthCardState,
  event: OAuthEvent,
): OAuthCardState {
  if (event.provider !== state.provider) return state;
  const log = event.text
    ? [...state.log, event.text].slice(-40)
    : state.log;
  if (event.kind === "done") {
    return {
      ...state,
      log,
      status: event.success ? "ready" : "error",
      message: event.message ?? null,
    };
  }
  return {
    ...state,
    log,
    status: state.status === "ready" ? "ready" : "running",
    url: event.url ?? state.url,
    userCode: event.userCode ?? state.userCode,
    message: event.kind === "status" ? (event.text ?? state.message) : state.message,
  };
}

export function oauthStatusLabel(status: OAuthCardState["status"]): string {
  switch (status) {
    case "running":
      return t("oauth.status.running");
    case "ready":
      return t("oauth.status.ready");
    case "error":
      return t("oauth.status.error");
    default:
      return t("oauth.status.idle");
  }
}
