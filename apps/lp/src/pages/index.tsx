import type { ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { homeOf, LOCALES, POLICIES, policyOf } from "../locales";
import { ORIGIN } from "../site";
import { Home } from "./Home";
import { NotFound } from "./NotFound";
import { Privacy } from "./Privacy";

/** 検索に出すページ。鍵は URL */
const LISTED = new Map<string, () => ReactElement>([
  ...LOCALES.map((locale) => [homeOf(locale), () => Home({ locale })] as const),
  ...POLICIES.map((locale) => [policyOf(locale), () => Privacy({ locale })] as const),
]);
const PAGES = new Map([
  ...LISTED,
  ["/404", () => NotFound({ locale: "en" })],
  ["/ja/404", () => NotFound({ locale: "ja" })],
]);

/** 日本語のページの HTML。使う文字のフォントを作るときに読む */
export const JAPANESE = [...PAGES.keys()].filter((path) => path.startsWith("/ja/"));

/** `path`（`/ja/index.html` など）のページを作る。`loads` は CSS と JavaScript の読み込みで、head の終わりに入れる。 */
export function render(path: string, loads = "") {
  const page = PAGES.get(path.replace(/(index)?\.html$/, ""));
  if (!page) throw new Error(`${path} の中身がない。src/pages/index.tsx に足す`);
  return `<!doctype html>${renderToStaticMarkup(page()).replace("</head>", `${loads.trim()}</head>`)}`;
}

export const sitemap = () =>
  `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${[...LISTED.keys()].map((path) => `<url><loc>${ORIGIN}${path}</loc></url>`).join("\n")}
</urlset>
`;
