import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { dictionaries, getLocale, setLocale, t, type TranslationKey } from "./index";

const SRC_ROOT = resolve(import.meta.dirname, "..", "..");

function walkTsFiles(dir: string, acc: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      walkTsFiles(full, acc);
    } else if (/\.(ts|tsx)$/.test(entry.name)) {
      acc.push(full);
    }
  }
  return acc;
}

function placeholdersOf(text: string): string[] {
  return [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
}

describe("i18n dictionaries and hygiene", () => {
  afterEach(() => {
    setLocale("en");
  });

  it("keeps EN and RU dictionaries in exact 1:1 key and placeholder parity", () => {
    const enKeys = Object.keys(dictionaries.en).sort() as TranslationKey[];
    const ruKeys = Object.keys(dictionaries.ru).sort() as TranslationKey[];
    expect(ruKeys).toEqual(enKeys);

    for (const key of enKeys) {
      const enVal = dictionaries.en[key];
      const ruVal = dictionaries.ru[key];
      expect(enVal.trim().length, `empty EN value for ${key}`).toBeGreaterThan(0);
      expect(ruVal.trim().length, `empty RU value for ${key}`).toBeGreaterThan(0);
      expect(placeholdersOf(ruVal), `placeholder mismatch for ${key}`).toEqual(
        placeholdersOf(enVal),
      );
    }
  });

  it("defaults to en and switches translations cleanly to ru and back", () => {
    expect(getLocale()).toBe("en");
    expect(t("common.language")).toBe("Language");

    setLocale("ru");
    expect(getLocale()).toBe("ru");
    expect(t("common.language")).toBe("Язык");

    setLocale("en");
    expect(getLocale()).toBe("en");
    expect(t("common.language")).toBe("Language");
  });

  it("keeps all Russian UI copy strictly inside src/lib/i18n/messages/", () => {
    const offenders: string[] = [];
    for (const file of walkTsFiles(SRC_ROOT)) {
      const rel = relative(SRC_ROOT, file).replace(/\\/g, "/");
      if (rel.startsWith("lib/i18n/messages/")) continue;
      if (rel === "lib/i18n/core.ts") continue;
      if (/\.test\.(ts|tsx)$/.test(rel)) continue;
      const source = readFileSync(file, "utf8");
      if (/[А-Яа-яЁё]/.test(source)) {
        offenders.push(rel);
      }
    }
    expect(offenders).toEqual([]);
  });

  it("keeps technical pi/rpc jargon out of user-facing components", () => {
    const forbidden = [/pi\s*·\s*rpc/i, /pi\s*·\s*built-in/i, /pi prompt templates/i];
    const offenders: string[] = [];
    const componentsRoot = join(SRC_ROOT, "components");
    for (const file of walkTsFiles(componentsRoot)) {
      const rel = relative(SRC_ROOT, file).replace(/\\/g, "/");
      if (/\.test\.(ts|tsx)$/.test(rel)) continue;
      const source = readFileSync(file, "utf8");
      for (const pattern of forbidden) {
        if (pattern.test(source)) {
          offenders.push(`${rel} matched ${pattern}`);
        }
      }
    }
    expect(offenders).toEqual([]);
  });
});
