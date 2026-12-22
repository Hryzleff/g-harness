import { useCallback } from "react";
import { baseDictionaries, type TranslationDictionary, type TranslationKey } from "./base";
import {
  formatPlural,
  getLocale,
  interpolate,
  intlLocale,
  isLocale,
  type Locale,
  pluralEn,
  pluralFr,
  pluralKey,
  pluralRu,
  selectPluralCategory,
  setLocale,
  SUPPORTED_LOCALES,
  useLocale,
} from "./core";
import { deMessages } from "./messages/de";
import { es419Messages } from "./messages/es-419";
import { esESMessages } from "./messages/es-ES";
import { frMessages } from "./messages/fr";
import { zhCNMessages } from "./messages/zh-CN";

export const dictionaries: Record<Locale, TranslationDictionary> = {
  en: baseDictionaries.en,
  ru: baseDictionaries.ru,
  "zh-CN": zhCNMessages,
  fr: frMessages,
  de: deMessages,
  "es-ES": esESMessages,
  "es-419": es419Messages,
};

export type { TranslationDictionary, TranslationKey };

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

export {
  formatPlural,
  getLocale,
  intlLocale,
  isLocale,
  pluralEn,
  pluralFr,
  pluralKey,
  pluralRu,
  selectPluralCategory,
  setLocale,
  SUPPORTED_LOCALES,
  useLocale,
};
export type { Locale };
