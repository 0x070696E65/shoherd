import { globSync } from "node:fs";
import { join } from "node:path";
import { defineConfig } from "vite";

const root = join(import.meta.dirname, "src");

export default defineConfig({
  root,
  publicDir: "../public",
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    // src に置いた HTML は、そのままの場所のページになる。
    rolldownOptions: {
      input: globSync("**/*.html", { cwd: root }).map((page) => join(root, page)),
    },
  },
});
