import { expect, test } from "vitest";
import { LANGUAGES, MESSAGES, translator } from "./i18n";

const placeholders = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort();

test.each(LANGUAGES)("%s は、日本語と同じ項目と差し込みを持つ", (language) => {
  const [messages, ja] = [MESSAGES[language], MESSAGES.ja];
  expect(Object.keys(messages).sort()).toEqual(Object.keys(ja).sort());
  for (const [key, text] of Object.entries(messages)) {
    expect(text, key).not.toBe("");
    expect(placeholders(text), key).toEqual(placeholders(ja[key]));
  }
});

test("差し込む値の中の波括弧や記号は、そのまま出す", () => {
  const t = translator("ja");
  expect(t("kill.done", { title: "{title} $& を直す" })).toBe(
    "{title} $& を直す のプロセスを終了しました",
  );
  expect(t("row.tokens", { count: 12_345 })).toBe("12,345 tokens");
});

test("対応していない言語は英語で表示する", () => {
  expect(translator("de")("nav.settings")).toBe("Settings");
});
