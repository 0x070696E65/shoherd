import process from "node:process";
import { defineConfig, devices } from "@playwright/test";

const viewport = { width: 1100, height: 760 };

// 匿名のデータと偽の実行部品で動く capataz-e2e を、テストごとに起動する。
export default defineConfig({
  testDir: "e2e",
  outputDir: "../../target/e2e",
  reporter: "list",
  // 指定しないと CPU の数の半分になり、CI では1件ずつになって E2E だけで3分かかる。
  workers: process.env.CI ? 2 : undefined,
  use: { locale: "ja-JP" },
  // 実際の画面は WebKit（macOS の WKWebView、Linux の WebKitGTK）で動く。
  projects: [
    { name: "webkit", use: { ...devices["Desktop Safari"], viewport } },
    { name: "chrome", use: { ...devices["Desktop Chrome"], channel: "chrome", viewport } },
  ],
});
