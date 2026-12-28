import { readFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { beforeEach, expect, test } from "vitest";
import { onRequestPost } from "../functions/api/click";

const SITE = "https://shoherd.pages.dev";
const TABLE = readFileSync(join(import.meta.dirname, "../migrations/0001_clicks.sql"), "utf8");
let db: DatabaseSync;

beforeEach(() => {
  db = new DatabaseSync(":memory:");
  db.exec(TABLE);
});

/** D1 の代わりに、手元の SQLite で同じ SQL を動かす。 */
const DB = {
  prepare: (sql: string) => ({
    bind: (...values: string[]) => ({
      run: () => Promise.resolve(db.prepare(sql).run(...values)),
    }),
  }),
};
async function click(body: string, origin = SITE) {
  const request = new Request(`${SITE}/api/click`, {
    method: "POST",
    headers: { Origin: origin },
    body,
  });
  const response = await onRequestPost({ request, env: { DB } });
  return response.status;
}
const counts = () => db.prepare("SELECT name, page, count FROM clicks ORDER BY name, page").all();

test("押された回数を、名前と言語ごとに足す", async () => {
  expect(await click('{"name":"download-hero","page":"ja"}')).toBe(204);
  expect(await click('{"name":"download-hero","page":"ja"}')).toBe(204);
  expect(await click('{"name":"linux","page":"zh-Hans"}')).toBe(204);
  expect(counts()).toMatchObject([
    { name: "download-hero", page: "ja", count: 2 },
    { name: "linux", page: "zh-Hans", count: 1 },
  ]);
});

test.each([
  '{"name":"unknown","page":"ja"}',
  '{"name":"linux","page":"de"}',
  '{"name":["linux"],"page":"ja"}',
  "null",
  "not json",
])("決めた名前と言語のほかは残さない: %s", async (body) => {
  expect(await click(body)).toBe(400);
  expect(counts()).toEqual([]);
});

test("ほかのサイトからは数えない", async () => {
  expect(await click('{"name":"linux","page":"ja"}', "https://example.com")).toBe(403);
  expect(counts()).toEqual([]);
});
