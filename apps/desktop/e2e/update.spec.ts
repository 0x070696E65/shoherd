import type { Page } from "@playwright/test";
import { button, expect, openSettings, saveSettings, tell, test } from "./app";

const header = (page: Page) => page.getByRole("navigation", { name: "メイン" });
const toast = (page: Page) => page.getByRole("status");

test("見つけた版は、押すまで入れず、進み具合を見せてから開き直す", async ({ page, app }) => {
  await expect(button(header(page), "更新して再起動")).toHaveCount(0);
  await app.control("release", { version: "0.2.0", stuck: true });
  const found = await app.control("check-update");
  expect(found.trayUpdate).toBe("0.2.0 に更新して再起動");

  await expect(button(header(page), "更新して再起動")).toBeVisible({ timeout: 10_000 });
  expect((await app.control("state")).restarts).toBe(0);
  await button(header(page), "更新して再起動").click();
  await expect(button(header(page), "更新中 42%")).toBeDisabled();
  expect((await app.control("state")).trayUpdate).toBe("更新しています…");

  await app.control("release", { version: "0.2.0" });
  await expect.poll(async () => (await app.control("state")).restarts).toBe(1);
});

test("更新できなければ理由を出し、もう一度頼める", async ({ page, app }) => {
  await app.control("release", { version: "0.2.0", broken: true });
  await openSettings(page, "アップデート");
  const panel = page.getByRole("region", { name: "設定" });
  await expect(panel).toContainText("バージョン 0.1.0");
  await button(panel, "今すぐ確認").click();
  await expect(panel).toContainText("0.2.0 があります");

  await button(panel, "更新して再起動").click();
  await expect(toast(page)).toHaveText("更新できませんでした: broken");
  await app.control("release", { version: "0.2.0" });
  await button(panel, "更新して再起動").click();
  await expect.poll(async () => (await app.control("state")).restarts).toBe(1);
});

test("設定から調べ、最新か、調べられなかったかが分かる", async ({ page, app }) => {
  await openSettings(page, "アップデート");
  const panel = page.getByRole("region", { name: "設定" });
  await button(panel, "今すぐ確認").click();
  await expect(panel).toContainText(/最新です（\d+:\d+:\d+ に確認）/);
  await app.control("release", { offline: true });
  await button(panel, "今すぐ確認").click();
  await expect(toast(page)).toHaveText("新しいバージョンを確認できませんでした");
  await expect(panel).toContainText("最新です");
});

test("メニューの「アップデートを確認」で、どの画面からでも調べて結果を出す", async ({
  page,
  app,
}) => {
  const panel = page.getByRole("region", { name: "設定" });
  await button(page, "会話履歴").click();
  await tell(page, "check-update");
  await expect(panel).toContainText(/最新です（\d+:\d+:\d+ に確認）/);
  await app.control("release", { version: "0.2.0" });
  await button(panel, "通知").click();
  await tell(page, "check-update");
  await expect(panel).toContainText("0.2.0 があります");
  await expect(button(panel, "更新して再起動")).toBeVisible();
  // 次に設定を開いたときは、いつもどおり「監視」から始まる。
  await button(page, "セッション").click();
  await button(page, "設定").click();
  await expect(page.getByLabel("監視を有効にする")).toBeVisible();
});

test("自動で確かめるかを選べ、起動し直しても残る", async ({ page, app }) => {
  await openSettings(page, "アップデート");
  const auto = page.getByLabel("新しいバージョンを自動で確認");
  await expect(auto).toBeChecked();
  await saveSettings(page, () => auto.click());
  await app.control("restart");
  await page.reload();
  await openSettings(page, "アップデート");
  await expect(auto).not.toBeChecked();
});

test("更新した後と、メニューから頼んで失敗したときに知らせる", async ({ page }) => {
  await tell(page, "updated", "0.2.0");
  await expect(toast(page)).toHaveText("0.2.0 に更新しました");
  await tell(page, "update-failed", { kind: "misplaced" });
  await expect(toast(page)).toContainText("「アプリケーション」フォルダに移してから");
  await tell(page, "update-failed", { kind: "unauthorized" });
  await expect(toast(page)).toHaveText("更新できませんでした: 管理者の確認が取れませんでした");
});

test("狭い画面でも、更新のボタンが切り替えや設定と重ならない", async ({ page, app }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await app.control("release", { version: "0.2.0" });
  await app.control("check-update");
  await page.reload();
  const update = await button(header(page), "更新して再起動").boundingBox();
  const settings = await button(page, "設定").boundingBox();
  const sessions = await button(page, "セッション").boundingBox();
  expect(update!.x + update!.width).toBeLessThanOrEqual(settings!.x);
  expect(settings!.x + settings!.width).toBeLessThanOrEqual(360);
  expect(update!.y + update!.height).toBeLessThanOrEqual(sessions!.y);
});
