import { expect, test } from "vitest";
import { onRequestGet } from "../functions/index";

const SITE = "https://shoherd.pages.dev";
/** 送り先。英語のページをそのまま見せるときは `/` */
async function visit(headers: Record<string, string>, path = "/") {
  const request = new Request(SITE + path, { headers });
  const response = await onRequestGet({ request, next: () => Promise.resolve(new Response("")) });
  return response.headers.get("Location") ?? "/";
}

test.each([
  ["ja,en-US;q=0.9,en;q=0.8", "/ja/"],
  ["ja-JP", "/ja/"],
  ["pt-BR,pt;q=0.9", "/pt/"],
  ["zh-TW,zh;q=0.9", "/zh-hant/"],
  ["zh-Hans-HK", "/zh-hans/"],
  ["zh", "/zh-hans/"],
  ["en-US,ja;q=0.9", "/"],
  ["en;q=0.5, ko;q=0.9", "/ko/"],
  ["de-DE,fr;q=0.7,en;q=0.3", "/fr/"],
  ["de", "/"],
  ["ja;q=0,en", "/"],
  ["*", "/"],
])("ブラウザーの言語 %s では %s を見せる", async (languages, page) => {
  expect(await visit({ "Accept-Language": languages })).toBe(page);
});

test("検索のロボットのように、言語を伝えないものには英語を見せる", async () => {
  expect(await visit({})).toBe("/");
});

test("サイトの中で英語を選んだら、送り返さない", async () => {
  expect(await visit({ "Accept-Language": "ja", Referer: `${SITE}/ja/` })).toBe("/");
  expect(await visit({ "Accept-Language": "ja", Referer: "https://github.com/" })).toBe("/ja/");
});

test("広告などの印は、送り先にも付ける", async () => {
  expect(await visit({ "Accept-Language": "ja" }, "/?utm_source=x")).toBe("/ja/?utm_source=x");
});
