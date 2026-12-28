import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import subsetFont from "subset-font";

const WEIGHTS = [400, 700, 800];
/** 著作権とライセンスの表示。フォントの中に残す */
const CREDITS = [0, 13, 14];
const { resolve } = createRequire(import.meta.url);

/** 日本語のフォントは1つ 1.2 MB あるので、`text` で使う文字だけにして src/assets/fonts に置く。 */
export async function writeFonts(text: string) {
  const folder = join(import.meta.dirname, "../src/assets/fonts");
  await mkdir(folder, { recursive: true });
  await Promise.all(
    WEIGHTS.map(async (weight) => {
      const file = `@fontsource/line-seed-jp/files/line-seed-jp-japanese-${weight}-normal.woff2`;
      const font = await subsetFont(await readFile(resolve(file)), text, {
        targetFormat: "woff2",
        preserveNameIds: CREDITS,
      });
      await writeFile(join(folder, `ja-${weight}.woff2`), font);
    }),
  );
}
