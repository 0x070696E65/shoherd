import { createContext, useContext } from "react";
import en from "../../../../locales/en.json";
import es from "../../../../locales/es.json";
import fr from "../../../../locales/fr.json";
import it from "../../../../locales/it.json";
import ja from "../../../../locales/ja.json";
import ko from "../../../../locales/ko.json";
import pt from "../../../../locales/pt.json";
import zhHans from "../../../../locales/zh-Hans.json";
import zhHant from "../../../../locales/zh-Hant.json";

export type Key = keyof typeof ja;

export const MESSAGES: Record<string, Record<string, string>> = {
  en,
  fr,
  pt,
  it,
  es,
  ja,
  ko,
  "zh-Hans": zhHans,
  "zh-Hant": zhHant,
};

/** 設定に並べる、それぞれの言語での名前。 */
/** 選択欄に出す名前。国旗は、訳文の書き方に合わせる（ポルトガル語はブラジル）。 */
export const LANGUAGES: [string, string][] = [
  ["en", "🇺🇸 English"],
  ["fr", "🇫🇷 Français"],
  ["pt", "🇧🇷 Português"],
  ["it", "🇮🇹 Italiano"],
  ["es", "🇪🇸 Español"],
  ["ja", "🇯🇵 日本語"],
  ["ko", "🇰🇷 한국어"],
  ["zh-Hans", "🇨🇳 中文（简体）"],
  ["zh-Hant", "🇹🇼 中文（繁體）"],
];

export interface Translator {
  (key: Key, values?: Record<string, string | number>): string;
  language: string;
}

export function translator(language: string): Translator {
  const messages = MESSAGES[language] ?? en;
  const translate = (key: Key, values: Record<string, string | number> = {}) =>
    (messages[key] ?? en[key] ?? key).replace(/\{(\w+)\}/g, (whole, name: string) => {
      const value = values[name];
      if (value === undefined) return whole;
      return typeof value === "number" ? value.toLocaleString(language) : value;
    });
  return Object.assign(translate, { language });
}

export const TranslatorContext = createContext(translator("en"));
export const useT = () => useContext(TranslatorContext);
