import process from "node:process";
import { defineConfig, devices } from "@playwright/test";

const viewport = { width: 1100, height: 760 };
const webkit = { name: "webkit", use: { ...devices["Desktop Safari"], viewport } };
const chrome = {
  name: "chrome",
  use: { ...devices["Desktop Chrome"], channel: "chrome", viewport },
};

// 匿名のデータと偽の実行部品で動く shoherd-e2e を、テストごとに起動する。
export default defineConfig({
  testDir: "e2e",
  outputDir: "../../target/e2e",
  reporter: "list",
  // どのテストも専用のサーバーを使うので、同じファイルの中も同時に動かせる。
  fullyParallel: true,
  // 指定しないと CPU の数の半分になり、CI の macOS では1件ずつになる。
  workers: process.env.CI ? 2 : undefined,
  use: { locale: "ja-JP" },
  // 実際の画面は WebKit（macOS の WKWebView、Linux の WebKitGTK）で動く。
  // CI では --project で1つずつ選び、別々の機械で同時に動かす。
  projects: [webkit, chrome],
});
