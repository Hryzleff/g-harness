import { useCallback } from "react";
import {
  formatPlural,
  getLocale,
  interpolate,
  isLocale,
  type Locale,
  pluralEn,
  pluralRu,
  setLocale,
  useLocale,
} from "./core";
import { chatMessages } from "./messages/chat";
import { commonMessages } from "./messages/common";
import { panelMessages } from "./messages/panels";

export const dictionaries = {
  en: {
    ...commonMessages.en,
    ...chatMessages.en,
    ...panelMessages.en,
  },
  ru: {
    ...commonMessages.ru,
    ...chatMessages.ru,
    ...panelMessages.ru,
  },
} as const;

export type TranslationKey = keyof typeof dictionaries.en;

export function t(
  key: TranslationKey,
  params?: Record<string, string | number>,
  locale: Locale = getLocale(),
): string {
  const template = dictionaries[locale][key];
  return interpolate(template, params);
}

export function useT() {
  const locale = useLocale();
  const translate = useCallback(
    (key: TranslationKey, params?: Record<string, string | number>) => t(key, params, locale),
    [locale],
  );
  return { t: translate, locale };
}

export { formatPlural, getLocale, isLocale, pluralEn, pluralRu, setLocale, useLocale };
export type { Locale };
