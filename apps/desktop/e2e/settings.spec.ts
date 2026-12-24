import { button, expect, row, test } from "./app";

test("初回の案内は、閉じると起動し直しても出ない", async ({ page, app }) => {
  const welcome = page.getByRole("complementary", { name: "監視を始めました" });
  await expect(welcome).toContainText("Claude Code: 会話ログ 12 件");
  await button(page, "閉じる").click();
  await expect(welcome).toHaveCount(0);
  await app.control("restart");
  await page.reload();
  await row(page, "run").waitFor();
  await expect(welcome).toHaveCount(0);
});

test("設定は起動し直しても残る", async ({ page, app }) => {
  await button(page, "設定").click();
  await page.getByLabel("CPU の警告色").fill("5");
  await page.getByLabel("CPU の警告色").press("Enter");
  await page.getByLabel("T3 Code").click();
  await expect(page.getByLabel("T3 Code")).not.toBeChecked();
  await page.waitForTimeout(300);
  await app.control("restart");
  await page.reload();
  await expect(page.getByLabel("CPU の警告色")).toHaveValue("5");
  await expect(page.getByLabel("T3 Code")).not.toBeChecked();
  await button(page, "セッション").click();
  await expect(row(page, "run").locator(".resource.high")).toHaveCount(1);
  await expect(page.getByLabel("ツール").getByText("T3 Code")).toHaveCount(0);
});

test("監視を止めると、変化を取り込まない", async ({ page, app }) => {
  await button(page, "設定").click();
  await page.getByLabel("常時監視を有効にする").click();
  await button(page, "セッション").click();
  await expect(page.getByText("常時監視 一時停止中")).toBeVisible();
  const { notified } = await app.control("complete", { session: "run" });
  expect(notified.filter(([, body]) => body.includes("一覧の並べ替えを修正"))).toEqual([]);
});

test("言語を選ぶと、すぐに切り替わる", async ({ page }) => {
  await button(page, "設定").click();
  await page.getByLabel("表示言語（Language）").selectOption("English");
  await expect(button(page, "Sessions")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
});

for (const [system, sessions] of [
  ["ja-JP", "セッション"],
  ["zh-TW", "工作階段"],
  ["zh-CN", "会话"],
  ["de-DE", "Sessions"],
]) {
  test.describe(system, () => {
    test.use({ args: ["--language", system] });
    test("初回は OS の言語で表示する", async ({ page }) => {
      await expect(button(page, sessions)).toBeVisible();
    });
  });
}
