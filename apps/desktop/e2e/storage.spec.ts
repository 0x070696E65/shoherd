import { rmSync } from "node:fs";
import type { Page } from "@playwright/test";
import { button, expect, hold, row, test } from "./app";

const panel = (page: Page) => page.locator(".session-detail");
const files = (page: Page) => panel(page).locator(".disk-tree li");

async function openStorage(page: Page, id: string) {
  await row(page, id).locator(".metrics").click();
  await button(page, "ストレージ").last().click();
}

test("作ったファイルとフォルダを並べ、フォルダは中を開ける", async ({ page, app }) => {
  await app.control("made");
  const answer = await hold(page, "session-files");
  await openStorage(page, "made");
  await expect(
    panel(page).getByRole("status", { name: "作ったファイルを調べています" }),
  ).toBeVisible();
  answer();
  // 作業フォルダの中のものは、そこからの場所で見せる。
  await expect(files(page)).toHaveText([/^dist\/.*2\.4 MB$/, /^plan\.md.*KB$/]);
  await expect(panel(page)).toContainText("2 件 2.41 MB");

  await files(page).first().locator(".disk-bytes").click();
  await expect(files(page)).toHaveText([/^dist\//, /^images\//, /^index\.html/, /^plan\.md/]);

  // 名前は Finder で、右のアイコンはテキストエディタで開く。
  await button(panel(page), "index.html").click();
  await panel(page).getByRole("button", { name: "plan.md をエディタで開く" }).click();
  await expect
    .poll(async () => (await app.control("state")).opened.slice(-2).join(" "))
    .toMatch(/dist\/index\.html.*plan\.md/);

  // 会話が進まなくても、更新を押せば調べ直す。
  const { root } = await app.control("state");
  rmSync(`${root}/work/made/plan.md`);
  await button(panel(page), "更新").click();
  await expect(files(page)).toHaveText([/^dist\//, /^images\//, /^index\.html/]);
});

test("作ったものがなければ、そのことを伝える", async ({ page }) => {
  await openStorage(page, "c1");
  await expect(panel(page)).toContainText("作ったファイルはまだありません");
});
