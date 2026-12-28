import { LOCALES } from "../../src/locales";
import { CLICKS } from "../../src/site";

/** Cloudflare D1 のうち、ここで使うところ */
type Database = {
  prepare: (sql: string) => {
    bind: (...values: string[]) => { run: () => Promise<unknown> };
  };
};
type Context = { request: Request; env: { DB: Database } };

const isListed = (list: readonly string[], value: unknown): value is string =>
  typeof value === "string" && list.includes(value);
/** 日付は日本時間で区切る。 */
const COUNT = `
  INSERT INTO clicks (day, name, page, count) VALUES (date('now', '+9 hours'), ?1, ?2, 1)
  ON CONFLICT (day, name, page) DO UPDATE SET count = count + 1`;

/** 押されたリンクを、日とページの言語ごとに数える。押した人の情報は残さない。 */
export async function onRequestPost({ request, env }: Context) {
  // ほかのサイトのページからは数えさせない。
  if (request.headers.get("Origin") !== new URL(request.url).origin) {
    return new Response(null, { status: 403 });
  }
  const click = (await request.json().catch(() => null)) as {
    name?: unknown;
    page?: unknown;
  } | null;
  const { name, page } = click ?? {};
  if (!isListed(CLICKS, name) || !isListed(LOCALES, page)) {
    return new Response(null, { status: 400 });
  }
  await env.DB.prepare(COUNT).bind(name, page).run();
  return new Response(null, { status: 204 });
}
