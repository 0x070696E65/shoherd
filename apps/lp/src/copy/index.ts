import en from "./en.json";
import es from "./es.json";
import fr from "./fr.json";
import it from "./it.json";
import ja from "./ja.json";
import ko from "./ko.json";
import pt from "./pt.json";
import zhHans from "./zh-Hans.json";
import zhHant from "./zh-Hant.json";
import appEn from "../../../../locales/en.json";
import appEs from "../../../../locales/es.json";
import appFr from "../../../../locales/fr.json";
import appIt from "../../../../locales/it.json";
import appJa from "../../../../locales/ja.json";
import appKo from "../../../../locales/ko.json";
import appPt from "../../../../locales/pt.json";
import appZhHans from "../../../../locales/zh-Hans.json";
import appZhHant from "../../../../locales/zh-Hant.json";
import type { Locale } from "../locales";

/** ページの文言。見出しの `|` は、空白のない日本語と中国語で、折り返してよい所。 */
export type Copy = typeof en;
export type AppText = typeof appEn;

/** `app` はアプリの翻訳。画面の見本に出す言葉を、アプリに合わせる。 */
export const COPY: Record<Locale, Copy & { app: AppText }> = {
  en: { ...en, app: appEn },
  es: { ...es, app: appEs },
  fr: { ...fr, app: appFr },
  it: { ...it, app: appIt },
  ja: { ...ja, app: appJa },
  ko: { ...ko, app: appKo },
  pt: { ...pt, app: appPt },
  "zh-Hans": { ...zhHans, app: appZhHans },
  "zh-Hant": { ...zhHant, app: appZhHant },
};
