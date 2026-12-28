/** アプリと同じ9言語。並びは、言語を選ぶ一覧の順。 */
export const LOCALES = ["en", "ja", "zh-Hans", "zh-Hant", "ko", "es", "fr", "it", "pt"] as const;
export type Locale = (typeof LOCALES)[number];

export const LANGUAGES: Record<Locale, string> = {
  en: "English",
  ja: "日本語",
  "zh-Hans": "简体中文",
  "zh-Hant": "繁體中文",
  ko: "한국어",
  es: "Español",
  fr: "Français",
  it: "Italiano",
  pt: "Português",
};

/** 言語ごとのトップページの場所。英語は `/`、ほかは `/ja/` のようになる。 */
export const homeOf = (locale: Locale) => (locale === "en" ? "/" : `/${locale.toLowerCase()}/`);
