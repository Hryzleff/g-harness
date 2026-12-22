import { chatMessages } from "./messages/chat";
import { commonMessages } from "./messages/common";
import { panelMessages } from "./messages/panels";

export const baseDictionaries = {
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

export type TranslationKey = keyof typeof baseDictionaries.en;
export type TranslationDictionary = Record<TranslationKey, string>;
