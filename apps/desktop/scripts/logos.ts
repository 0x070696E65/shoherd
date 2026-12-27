// 左上の印から保存できるロゴの画像を、app-icon.svg から作る。
// 実行: pnpm --filter desktop icons:logo
import { readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const root = fileURLToPath(new URL("../", import.meta.url));
const output = `${root}logos/shoherd-`;

/** `text` から、必ずある `part` を除く。 */
const without = (text: string, part: RegExp) => {
  if (!part.test(text)) throw new Error(`${part} がない`);
  return text.replace(part, "");
};
const sheepOf = (svg: string) => {
  const found = svg.match(/ d="(M[^"]+)"/)?.[1];
  if (!found) throw new Error("羊の線がない");
  return found;
};

const icon = without(await readFile(`${root}app-icon.svg`, "utf8"), /\n\s*<!--.*?-->/);
const foreground = without(
  without(icon, /<linearGradient id="bg".*?<\/linearGradient>/),
  /\n\s*<rect [^>]*\/>/,
);
// 名前の文字は輪郭にしてあるので、羊だけを描き直す。
const name = await readFile(`${output}logo-white.svg`, "utf8");
const white = name.replace(sheepOf(name), sheepOf(icon));
const black = white.replace('fill="#fff"', 'fill="#101013"');

const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage();
for (const [file, svg] of Object.entries({
  icon,
  foreground,
  "logo-white": white,
  "logo-black": black,
})) {
  await writeFile(`${output}${file}.svg`, svg);
  const [width, height] = ["width", "height"].map((key) =>
    Number(svg.match(new RegExp(`<svg[^>]* ${key}="(\\d+)"`))?.[1]),
  );
  await page.setViewportSize({ width, height });
  await page.setContent(`<style>body { margin: 0 } svg { display: block }</style>${svg}`);
  await page.screenshot({ path: `${output}${file}.png`, omitBackground: true });
}
await browser.close();
