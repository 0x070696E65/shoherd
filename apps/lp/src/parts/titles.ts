import type { Locale } from "../locales";

const EN = {
  sort: "Fix sorting in the list",
  types: "Clean up type definitions",
  tests: "Add tests",
  login: "Fix the login screen",
  filter: "Add filters to search results",
  nightly: "Speed up the nightly job",
  notes: "Summarize the research notes",
  migration: "Plan the database migration",
  question: "Move the existing data too?",
  filtered: "Added the filters.",
};
const JA: typeof EN = {
  sort: "一覧の並べ替えを修正",
  types: "型定義を整理",
  tests: "テストを追加",
  login: "ログイン画面の修正",
  filter: "検索の結果を絞り込む",
  nightly: "夜間処理を高速化",
  notes: "調査結果をまとめて",
  migration: "DB の移行方針",
  question: "既存のデータも移しますか？",
  filtered: "絞り込みを追加しました。",
};

/** 見本のセッションの名前と、していること。アプリの画面の画像と同じで、日本語のほかは英語。 */
export const titlesOf = (locale: Locale) => (locale === "ja" ? JA : EN);
