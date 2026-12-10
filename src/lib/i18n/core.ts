import { useSyncExternalStore } from "react";

export type Locale = "en" | "ru";

export function isLocale(value: unknown): value is Locale {
  return value === "en" || value === "ru";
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

export function formatPlural(
  n: number,
  forms: { en: [string, string]; ru: [string, string, string] },
  locale: Locale = getLocale(),
): string {
  return locale === "ru"
    ? pluralRu(n, forms.ru[0], forms.ru[1], forms.ru[2])
    : pluralEn(n, forms.en[0], forms.en[1]);
}
