/** SNS でリンクを貼ったときに出る画像を、書き出したトップページの冒頭から作る。 */
import { join } from "node:path";
import { chromium } from "@playwright/test";
import { preview } from "vite";
import { homeOf, LOCALES } from "../src/locales.ts";

const root = join(import.meta.dirname, "..");
/** 見出しと画面だけを残し、1200×630 に収める */
const STYLE = `
  .site-header, .lead, .actions, .note { display: none !important; }
  .hero { padding-top: 44px !important; }
  h1 { font-size: 64px !important; }
  h1:lang(ja), h1:lang(ko), h1:lang(zh-Hans), h1:lang(zh-Hant) { font-size: 70px !important; }
  .desktop { margin-top: 104px !important; }
  .walker-3 { --w: 124px !important; }
`;

const server = await preview({ configFile: join(root, "vite.config.ts"), preview: { port: 4179 } });
const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage({
  viewport: { width: 1240, height: 651 },
  deviceScaleFactor: 1200 / 1240,
  reducedMotion: "reduce",
});
for (const locale of LOCALES) {
  await page.goto(`http://localhost:4179${homeOf(locale)}`, { waitUntil: "networkidle" });
  await page.addStyleTag({ content: STYLE });
  await page.screenshot({
    path: join(root, `public/og/${locale}.jpg`),
    quality: 88,
    scale: "device",
  });
}
await browser.close();
await server.close();
