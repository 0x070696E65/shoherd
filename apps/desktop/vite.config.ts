import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;
const { libraries } = JSON.parse(
  readFileSync(new URL("src/settings/licenses.json", import.meta.url), "utf8"),
) as { libraries: unknown[] };

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react()],
  define: { LIBRARY_COUNT: libraries.length },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // CSP で data: の画像を許さないため、小さい画像も埋め込まない。
  build: { assetsInlineLimit: 0 },
  test: { include: ["src/**/*.test.ts"] },
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
