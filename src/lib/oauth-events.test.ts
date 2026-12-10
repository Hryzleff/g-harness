import { beforeEach, describe, expect, it } from "vitest";
import { setLocale } from "./i18n";
import { applyOAuthEvent, emptyOAuthState, oauthStatusLabel } from "./oauth-events";
import type { OAuthEvent } from "./types";

function event(overrides: Partial<OAuthEvent>): OAuthEvent {
  return {
    provider: "openai",
    kind: "output",
    done: false,
    success: false,
    ...overrides,
  };
}

beforeEach(() => {
  setLocale("en");
});

describe("oauth event reducer", () => {
  it("exposes a clean sign-in link", () => {
    const state = applyOAuthEvent(
      emptyOAuthState("openai"),
      event({
        kind: "url",
        url: "https://auth.example.test/authorize",
        text: "Open this URL",
      }),
    );
    expect(state.status).toBe("running");
    expect(state.url).toBe("https://auth.example.test/authorize");
  });

  it("exposes a device code and verification URL", () => {
    const state = applyOAuthEvent(
      emptyOAuthState("github-copilot"),
      event({
        provider: "github-copilot",
        kind: "device_code",
        url: "https://github.com/login/device",
        userCode: "ABCD-1234",
      }),
    );
    expect(state.userCode).toBe("ABCD-1234");
    expect(state.url).toBe("https://github.com/login/device");
  });

  it("marks a successful login ready and a failed one error", () => {
    const ready = applyOAuthEvent(
      emptyOAuthState("xai"),
      event({ provider: "xai", kind: "done", done: true, success: true, message: "ok" }),
    );
    expect(ready.status).toBe("ready");
    const failed = applyOAuthEvent(
      emptyOAuthState("xai"),
      event({ provider: "xai", kind: "done", done: true, success: false }),
    );
    expect(failed.status).toBe("error");
  });

  it("ignores another provider's late event", () => {
    const state = emptyOAuthState("openai-codex");
    expect(
      applyOAuthEvent(
        state,
        event({ provider: "openai", kind: "done", done: true, success: true }),
      ),
    ).toBe(state);
  });

  it("labels the card states in en by default and switches to ru", () => {
    expect(oauthStatusLabel("idle")).toBe("OAuth");
    expect(oauthStatusLabel("running")).toBe("signing in…");
    expect(oauthStatusLabel("ready")).toBe("connected");
    expect(oauthStatusLabel("error")).toBe("error");

    setLocale("ru");
    expect(oauthStatusLabel("idle")).toBe("OAuth");
    expect(oauthStatusLabel("running")).toBe("вход…");
    expect(oauthStatusLabel("ready")).toBe("подключено");
    expect(oauthStatusLabel("error")).toBe("ошибка");
  });
});
