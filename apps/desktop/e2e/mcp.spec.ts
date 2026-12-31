import type { Page } from "@playwright/test";
import { button, expect, openSettings, saveSettings, test } from "./app";

/** ほかの項目も、隠したまま残っている。 */
const tool = (page: Page, name: string) =>
  page.locator(".settings-section:not([hidden]) .setting-row", { hasText: name });
const toast = (page: Page) => page.locator(".toast");

test("エージェントに登録すると、次のセッションから使えると分かり、解除もできる", async ({
  page,
  app,
}) => {
  await openSettings(page, "MCP");
  const codex = tool(page, "Codex");
  await expect(codex).toContainText("未登録");
  await expect(tool(page, "Grok Build")).toContainText("未インストール");
  await expect(tool(page, "Grok Build").getByRole("button")).toHaveCount(0);

  await button(page, "Codex に登録").click();
  await expect(codex).toContainText("登録済み");
  await expect(toast(page)).toHaveText("Codex に登録しました。次に始めるセッションから使えます");
  await expect(tool(page, "Claude Code")).toContainText("未登録");
  expect((await app.control("state")).registered).toEqual([["codex", true]]);

  await button(page, "Codex から解除").click();
  await expect(codex).toContainText("未登録");
});

test("加えたアカウントに登録していなければ、足すことも、外すこともできる", async ({
  page,
  app,
}) => {
  await openSettings(page, "MCP");
  await button(page, "Claude Code に登録").click();
  const claude = tool(page, "Claude Code");
  await expect(claude).toContainText("登録済み");
  await app.control("account", { folder: "claude-work" });
  await app.control("pick", { folder: "claude-work" });
  await openSettings(page, "監視");
  await page.locator(".provider", { hasText: "Claude Code" }).locator(".provider-head").click();
  await saveSettings(page, () => button(page, "別のアカウントの保存先").click());
  await openSettings(page, "MCP");
  await expect(claude).toContainText("一部のアカウントだけ登録済み");
  await expect(button(page, "Claude Code に登録")).toBeVisible();
  await button(page, "Claude Code から解除").click();
  await expect(claude).toContainText("未登録");
});

test("OpenCode は、設定のファイルを開いて外してもらう", async ({ page, app }) => {
  await app.control("install");
  await openSettings(page, "MCP");
  await button(page, "OpenCode に登録").click();
  await button(page, "OpenCode の設定を開く").click();
  await expect
    .poll(async () => (await app.control("state")).opened.at(-1))
    .toMatch(/^Text\(.*opencode\.json"\)$/);
  // 入れると、T3 Code の行も出る。
  await expect(tool(page, "T3 Code")).toContainText("登録したエージェントから使えます");
});

test("登録できなければ、そのことを伝える", async ({ page, app }) => {
  await app.control("cannot-register");
  await openSettings(page, "MCP");
  await expect(tool(page, "T3 Code")).toHaveCount(0);
  await button(page, "Codex に登録").click();
  await expect(toast(page)).toHaveText("Codex に登録できませんでした");
  await expect(tool(page, "Codex")).toContainText("未登録");
  await expect(button(page, "Codex に登録")).toBeEnabled();
});

test("会話の中身を渡すかは、起動し直しても残る", async ({ page, app }) => {
  await openSettings(page, "MCP");
  const share = page.getByRole("switch", { name: "会話の中身も渡す" });
  await expect(share).toBeChecked();
  await saveSettings(page, () => share.click());
  await app.control("restart");
  await page.reload();
  await openSettings(page, "MCP");
  await expect(share).not.toBeChecked();
});

test.describe("読み取り専用", () => {
  test.use({ args: ["--read-only"] });

  test("登録のボタンを出さない", async ({ page }) => {
    await openSettings(page, "MCP");
    await expect(tool(page, "Codex")).toContainText("未登録");
    await expect(button(page, "Codex に登録")).toHaveCount(0);
  });
});
