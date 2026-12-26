import type { Page } from "@playwright/test";
import { button, openSettings, expect, openMenu, row, test } from "./app";

/** 画面から届いた頼みごとを、種類ごとに数える。 */
function countCalls(page: Page) {
  const counts = new Map<string, number>();
  page.on("request", (request) => {
    if (!request.url().endsWith("/call")) return;
    const { type } = request.postDataJSON() as { type: string };
    counts.set(type, (counts.get(type) ?? 0) + 1);
  });
  return (type: string) => counts.get(type) ?? 0;
}

const setHidden = (page: Page, hidden: boolean) =>
  page.evaluate((value) => {
    Object.defineProperty(document, "hidden", { value, configurable: true });
    const visibilityState = value ? "hidden" : "visible";
    Object.defineProperty(document, "visibilityState", {
      value: visibilityState,
      configurable: true,
    });
    document.dispatchEvent(new Event("visibilitychange", { bubbles: true }));
  }, hidden);

test("進行中の経過時間は、一覧を取り直さなくても進む", async ({ page }) => {
  const duration = row(page, "run").locator(".duration");
  await expect(duration).toBeVisible();
  await page.route("**/call", () => {});
  const before = await duration.textContent();
  await expect(duration).not.toHaveText(before!);
  const next = await duration.textContent();
  await expect(duration).not.toHaveText(next!);
});

test("知らせは、しばらくすると消える", async ({ page }) => {
  await openSettings(page, "プロバイダー");
  await page.getByRole("button", { name: /^Claude Code/ }).click();
  await page.getByLabel("Claude Code の保存先", { exact: true }).fill("work");
  await page.keyboard.press("Enter");
  await expect(page.locator(".toast")).toBeVisible();
  await expect(page.locator(".toast")).toBeHidden();
});

test("画面が隠れている間は取りに行かず、見えたらすぐに取りに行く", async ({ page }) => {
  const calls = countCalls(page);
  await expect(row(page, "run")).toBeVisible();
  await expect.poll(() => calls("snapshot")).toBeGreaterThan(0);
  await setHidden(page, true);
  await page.waitForTimeout(300);
  const before = calls("snapshot");
  await page.waitForTimeout(4500);
  expect(calls("snapshot")).toBe(before);
  await setHidden(page, false);
  await expect.poll(() => calls("snapshot"), { timeout: 1000 }).toBeGreaterThan(before);
});

test("一覧でない画面では、一覧を取りに行かない", async ({ page }) => {
  const calls = countCalls(page);
  await button(page, "設定").click();
  await page.waitForTimeout(300);
  const before = calls("snapshot");
  await page.waitForTimeout(4500);
  expect(calls("snapshot")).toBe(before);
});

test("ゴミ箱の確認は開くたびに調べ直し、調べられなければ閉じて知らせる", async ({ page }) => {
  const calls = countCalls(page);
  const open = async () => {
    await openMenu(page, "run");
    await button(page, "会話をゴミ箱に移す").click();
  };
  await open();
  await expect(page.getByRole("dialog")).toContainText("使用中の可能性がある会話 1 件");
  await button(page, "キャンセル").click();
  await open();
  await expect.poll(() => calls("plan-conversation")).toBe(2);
  await button(page, "キャンセル").click();

  await page.route("**/call", async (route) => {
    const isPlan = route.request().postDataJSON().type === "plan-conversation";
    if (isPlan) await route.fulfill({ json: { error: { kind: "not-found" } } });
    else await route.continue();
  });
  await open();
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.locator(".toast")).toBeVisible();
});
