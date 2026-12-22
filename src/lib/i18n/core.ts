import { useSyncExternalStore } from "react";

export const SUPPORTED_LOCALES = [
  "en",
  "ru",
  "zh-CN",
  "fr",
  "de",
  "es-ES",
  "es-419",
] as const;

export type Locale = (typeof SUPPORTED_LOCALES)[number];

export const INTL_LOCALES: Record<Locale, string> = {
  en: "en-US",
  ru: "ru-RU",
  "zh-CN": "zh-CN",
  fr: "fr-FR",
  de: "de-DE",
  "es-ES": "es-ES",
  "es-419": "es-419",
};

export function intlLocale(locale: Locale = getLocale()): string {
  return INTL_LOCALES[locale];
}

export function isLocale(value: unknown): value is Locale {
  return typeof value === "string" && (SUPPORTED_LOCALES as readonly string[]).includes(value);
}

export function defineMessages<const T extends Record<string, string>>(pair: {
  en: T;
  ru: { [K in keyof T]: string };
}) {
  return pair;
}

let currentLocale: Locale = "en";
const listeners = new Set<() => void>();

export function getLocale(): Locale {
  return currentLocale;
}

export function setLocale(next: Locale): void {
  if (typeof document !== "undefined") {
    document.documentElement.lang = next;
  }
  if (currentLocale === next) return;
  currentLocale = next;
  for (const listener of listeners) {
    listener();
  }
}

export function subscribeLocale(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useLocale(): Locale {
  return useSyncExternalStore(subscribeLocale, getLocale, getLocale);
}

export function interpolate(
  template: string,
  params?: Record<string, string | number>,
): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    name in params ? String(params[name]) : match,
  );
}

/** Russian plural selector: 1 ("шаг"), 2–4 ("шага"), 5+ ("шагов"). */
export function pluralRu(n: number, one: string, few: string, many: string): string {
  const abs = Math.abs(n) % 100;
  const mod10 = abs % 10;
  if (abs >= 11 && abs <= 14) return many;
  if (mod10 === 1) return one;
  if (mod10 >= 2 && mod10 <= 4) return few;
  return many;
}

/** English plural selector: 1 -> singular, otherwise plural. */
export function pluralEn(n: number, one: string, many: string): string {
  return Math.abs(n) === 1 ? one : many;
}

/** French plural selector: 0 and 1 -> singular, otherwise plural. */
export function pluralFr(n: number, one: string, many: string): string {
  const abs = Math.abs(n);
  return abs === 0 || abs === 1 ? one : many;
}

export type PluralCategory = "one" | "few" | "many";

export function selectPluralCategory(
  n: number,
  locale: Locale = getLocale(),
): PluralCategory {
  if (locale === "ru") return pluralRu(n, "one", "few", "many") as PluralCategory;
  if (locale === "zh-CN") return "many";
  if (locale === "fr") return pluralFr(n, "one", "many") as PluralCategory;
  return pluralEn(n, "one", "many") as PluralCategory;
}

export function pluralKey<K extends string>(
  n: number,
  keys: { one: K; few: K; many: K },
  locale: Locale = getLocale(),
): K {
  return keys[selectPluralCategory(n, locale)];
}

export type PluralForms = {
  en: [string, string];
  ru: [string, string, string];
  "zh-CN": [string];
  fr: [string, string];
  de: [string, string];
  "es-ES": [string, string];
  "es-419": [string, string];
};

export function formatPlural(
  n: number,
  forms: PluralForms,
  locale: Locale = getLocale(),
): string {
  switch (locale) {
    case "ru":
      return pluralRu(n, forms.ru[0], forms.ru[1], forms.ru[2]);
    case "zh-CN":
      return forms["zh-CN"][0];
    case "fr":
      return pluralFr(n, forms.fr[0], forms.fr[1]);
    case "de":
      return pluralEn(n, forms.de[0], forms.de[1]);
    case "es-ES":
      return pluralEn(n, forms["es-ES"][0], forms["es-ES"][1]);
    case "es-419":
      return pluralEn(n, forms["es-419"][0], forms["es-419"][1]);
    default:
      return pluralEn(n, forms.en[0], forms.en[1]);
  }
}
