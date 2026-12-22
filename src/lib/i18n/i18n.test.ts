import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
  dictionaries,
  formatPlural,
  getLocale,
  intlLocale,
  selectPluralCategory,
  setLocale,
  SUPPORTED_LOCALES,
  t,
  type Locale,
  type TranslationKey,
} from "./index";
import { chatPlurals } from "./messages/chat";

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

const NATIVE_RUSSIAN_KEYS = new Set<TranslationKey>([
  "common.language.ru",
  "settings.appearance.language.ru",
]);

describe("i18n dictionaries and hygiene", () => {
  afterEach(() => {
    setLocale("en");
  });

  it("keeps all 7 locale dictionaries in exact 1:1 key and placeholder parity with EN", () => {
    const enKeys = Object.keys(dictionaries.en).sort() as TranslationKey[];
    expect(SUPPORTED_LOCALES).toEqual(["en", "ru", "zh-CN", "fr", "de", "es-ES", "es-419"]);

    for (const locale of SUPPORTED_LOCALES) {
      const dict = dictionaries[locale];
      const keys = Object.keys(dict).sort() as TranslationKey[];
      expect(keys, `key parity mismatch for ${locale}`).toEqual(enKeys);

      for (const key of enKeys) {
        const enVal = dictionaries.en[key];
        const val = dict[key];
        expect(val.trim().length, `empty ${locale} value for ${key}`).toBeGreaterThan(0);
        expect(placeholdersOf(val), `placeholder mismatch in ${locale} for ${key}`).toEqual(
          placeholdersOf(enVal),
        );
        if (locale !== "ru" && !NATIVE_RUSSIAN_KEYS.has(key)) {
          expect(/[А-Яа-яЁё]/.test(val), `unexpected Cyrillic in ${locale} for ${key}`).toBe(false);
        }
      }
    }
  });

  it("switches translations cleanly across all 7 supported locales", () => {
    const expected: Record<Locale, string> = {
      en: "Language",
      ru: "Язык",
      "zh-CN": "语言",
      fr: "Langue",
      de: "Sprache",
      "es-ES": "Idioma",
      "es-419": "Idioma",
    };

    expect(getLocale()).toBe("en");
    for (const locale of SUPPORTED_LOCALES) {
      setLocale(locale);
      expect(getLocale()).toBe(locale);
      expect(t("common.language")).toBe(expected[locale]);
      expect(intlLocale(locale)).toBeTruthy();
    }

    // Regional Spanish distinction between Spain and Latin America.
    expect(t("settings.title", undefined, "es-ES")).toBe("Ajustes");
    expect(t("settings.title", undefined, "es-419")).toBe("Configuración");
    expect(t("common.delete", undefined, "es-ES")).toBe("Borrar");
    expect(t("common.delete", undefined, "es-419")).toBe("Eliminar");
  });

  it("applies locale-specific plural rules for all 7 locales", () => {
    expect(selectPluralCategory(0, "fr")).toBe("one");
    expect(selectPluralCategory(1, "fr")).toBe("one");
    expect(selectPluralCategory(2, "fr")).toBe("many");
    expect(selectPluralCategory(0, "en")).toBe("many");
    expect(selectPluralCategory(1, "zh-CN")).toBe("many");
    expect(selectPluralCategory(2, "ru")).toBe("few");
    expect(selectPluralCategory(5, "ru")).toBe("many");

    expect(formatPlural(0, chatPlurals.error, "fr")).toBe("erreur");
    expect(formatPlural(2, chatPlurals.error, "fr")).toBe("erreurs");
    expect(formatPlural(3, chatPlurals.error, "zh-CN")).toBe("个错误");
    expect(formatPlural(2, chatPlurals.read, "de")).toBe("Lesevorgänge");
    expect(formatPlural(2, chatPlurals.taskRunning, "es-ES")).toBe("tareas en curso");
    expect(formatPlural(2, chatPlurals.taskRunning, "es-419")).toBe("tareas en ejecución");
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
