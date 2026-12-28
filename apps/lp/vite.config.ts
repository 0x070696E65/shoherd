import { globSync } from "node:fs";
import { join } from "node:path";
import { defineConfig, runnerImport, type Plugin } from "vite";
import { writeFonts } from "./scripts/fonts.ts";
import type * as Pages from "./src/pages/index.tsx";

const root = join(import.meta.dirname, "src");

/** src に置いた HTML の中身を、src/pages の部品から作る。 */
async function loadPages(): Promise<Plugin> {
  const { module, dependencies } = await runnerImport<typeof Pages>(join(root, "pages/index.tsx"));
  const { render, sitemap, JAPANESE } = module;
  await writeFonts(JAPANESE.map((path) => render(path)).join(""));
  return {
    name: "shoherd-pages",
    transformIndexHtml: { order: "pre", handler: (loads, { path }) => render(path, loads) },
    generateBundle() {
      this.emitFile({ type: "asset", fileName: "sitemap.xml", source: sitemap() });
    },
    // 部品はブラウザーで動くものではないので、変えたら読み直す。
    configureServer(server) {
      server.watcher.on("change", (file) => {
        if (dependencies.includes(file)) void server.restart();
      });
    },
  };
}

export default defineConfig(async () => ({
  root,
  publicDir: "../public",
  plugins: [await loadPages()],
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    // 画像を HTML に埋め込まない。どの言語のページでも、読み込み済みのものを使える。
    assetsInlineLimit: 0,
    // src に置いた HTML は、そのままの場所のページになる。
    rolldownOptions: {
      input: globSync("**/*.html", { cwd: root }).map((page) => join(root, page)),
    },
  },
}));
