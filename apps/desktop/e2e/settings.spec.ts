import { button, expect, openMenu, row, test } from "./app";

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

test("メニューの「設定」で、どの画面からでも設定が開く", async ({ page }) => {
  await button(page, "会話履歴").click();
  await page.evaluate(() => dispatchEvent(new Event("open-settings")));
  await expect(page.getByLabel("常時監視を有効にする")).toBeVisible();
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

  const duration = row(page, "run").locator(".duration");
  const before = await duration.textContent();
  await page.waitForTimeout(2500);
  await expect(duration).toHaveText(before!);
  await expect(row(page, "run")).toContainText("進行中");

  // 自分の操作はすぐに反映する。
  await openMenu(page, "stop");
  await button(page, "監視対象から外す").click();
  await expect(row(page, "stop")).toHaveCount(0);

  // 止めたまま起動し直しても、一覧は出る。
  await app.control("restart");
  await page.reload();
  await expect(page.locator(".session-item")).toHaveCount(12);
});

test("ログの場所は、使えない書き方なら前の値に戻す", async ({ page }) => {
  await button(page, "設定").click();
  const place = page.getByLabel("Claude Code のログの場所");
  await place.fill("~/logs");
  await place.press("Enter");
  await expect(place).toHaveValue(/^\/.*\/work\/logs$/);
  const saved = await place.inputValue();
  await place.fill("logs");
  await place.press("Enter");
  await expect(page.locator(".toast")).toContainText("「/」か「~/」で始まる場所");
  await expect(place).toHaveValue(saved);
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
