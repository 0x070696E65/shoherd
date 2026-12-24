import { defineConfig, devices } from "@playwright/test";

// 匿名のデータと偽の実行部品で動く capataz-e2e を、テストごとに起動する。
export default defineConfig({
  testDir: "e2e",
  outputDir: "../../target/e2e",
  reporter: "list",
  use: {
    ...devices["Desktop Chrome"],
    channel: "chrome",
    viewport: { width: 1100, height: 760 },
    locale: "ja-JP",
  },
});
