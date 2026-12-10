import { describe, expect, it } from "vitest";
import { unmaskWithVault } from "./dlp";
import type { VaultEntry } from "./types";

function entry(token: string, original: string, category = "TERM"): VaultEntry {
  return {
    sessionId: "s1",
    token,
    original,
    category,
    source: "ner",
    createdAt: "2026-12-10T00:00:00Z",
  };
}

describe("unmaskWithVault", () => {
  it("returns original text unchanged when vault is empty or no placeholders exist", () => {
    expect(unmaskWithVault("Привет мир", [])).toBe("Привет мир");
    expect(unmaskWithVault("Без плейсхолдеров", [entry("{{PERSON_1}}", "Анна")])).toBe(
      "Без плейсхолдеров",
    );
  });

  it("restores multiple Russian and technical placeholders cleanly", () => {
    const entries = [
      entry("{{PERSON_1}}", "Анна Соколова", "PERSON"),
      entry("{{ORG_1}}", "ООО «Волга-Трейд»", "ORG"),
      entry("{{EMAIL_1}}", "a.sokolova@volga-trade.ru", "EMAIL"),
    ];
    const masked =
      "Отправьте договор {{ORG_1}} менеджеру {{PERSON_1}} ({{EMAIL_1}}). Копия: {{PERSON_1}}.";
    expect(unmaskWithVault(masked, entries)).toBe(
      "Отправьте договор ООО «Волга-Трейд» менеджеру Анна Соколова (a.sokolova@volga-trade.ru). Копия: Анна Соколова.",
    );
  });

  it("replaces longest tokens first so {{ORG_10}} is never clobbered by shorter tokens", () => {
    const entries = [
      entry("{{ORG_1}}", "Альфа", "ORG"),
      entry("{{ORG_10}}", "Десятая Компания", "ORG"),
    ];
    expect(unmaskWithVault("{{ORG_10}} и {{ORG_1}}", entries)).toBe("Десятая Компания и Альфа");
  });
});
