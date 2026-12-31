import type { Page } from "@playwright/test";
import { button, expect, openSettings, saveSettings, test } from "./app";

/** ほかの項目も、隠したまま残っている。 */
const shown = (page: Page) => page.locator(".settings-section:not([hidden])");
const tool = (page: Page, name: string) => shown(page).locator(".provider", { hasText: name });
const t3 = (page: Page) => shown(page).locator(".setting-row", { hasText: "T3 Code" });
const command = (page: Page, name: string) => tool(page, name).locator(".command code");
const toast = (page: Page) => page.locator(".toast");

test("エージェントに登録すると、次のセッションから使えると分かり、解除もできる", async ({
  page,
  app,
}) => {
  await openSettings(page, "MCP");
  const codex = tool(page, "Codex");
  await expect(codex).toContainText("未登録");
  await expect(tool(page, "Grok Build")).toContainText("未インストール");
  await expect(button(page, "Grok Build に登録")).toHaveCount(0);
  await expect(tool(page, "Grok Build").locator(".provider-toggle")).toBeDisabled();

  await button(page, "Codex に登録").click();
  await expect(codex).toContainText("登録済み");
  await expect(toast(page)).toHaveText("Codex に登録しました。次に始めるセッションから使えます");
  await expect(tool(page, "Claude Code")).toContainText("未登録");
  expect((await app.control("state")).registered).toEqual([["codex", true]]);

  await button(page, "Codex から解除").click();
  await expect(codex).toContainText("未登録");
});

test("行を開くと、ボタンで動くコマンドが見え、写すことも、ターミナルで動かすこともできる", async ({
  page,
  context,
  app,
  browserName,
}) => {
  if (browserName === "chromium") await context.grantPermissions(["clipboard-write"]);
  await openSettings(page, "MCP");
  // 使える最初の行だけを開いておく。
  await expect(command(page, "Claude Code")).toContainText(
    "claude mcp add --scope user shoherd --",
  );
  await expect(shown(page).locator(".command")).toHaveCount(1);

  await tool(page, "Codex").locator(".provider-toggle").click();
  await expect(command(page, "Codex")).toContainText("codex mcp add shoherd --");
  await button(page, "Codex のコマンドをコピー").click();
  await expect(toast(page)).toHaveText("コピーしました");
  await button(page, "Codex のコマンドをターミナルで実行").click();
  await expect
    .poll(async () => (await app.control("state")).opened.at(-1))
    .toMatch(/^Run .*codex mcp add shoherd/);
  expect((await app.control("state")).registered).toEqual([]);

  // 登録すると、同じ場所に外すコマンドが出る。
  await button(page, "Codex に登録").click();
  await expect(command(page, "Codex")).toContainText("codex mcp remove shoherd");
  await tool(page, "Codex").locator(".provider-toggle").click();
  await expect(command(page, "Codex")).toHaveCount(0);
});

test("プロジェクトごとに登録でき、全体の登録とは別になる", async ({ page, app }) => {
  await openSettings(page, "MCP");
  await expect(page.getByLabel(/^プロジェクト: /)).toHaveCount(0);
  const scope = page.getByRole("group", { name: "登録先" });
  await scope.getByRole("button", { name: "プロジェクト" }).click();

  // 最近使ったものから選ぶ。
  const project = page.getByLabel(/^プロジェクト: /);
  await expect(project).toBeVisible();
  await project.click();
  const choices = page.getByRole("dialog", { name: "プロジェクト" });
  await choices.getByRole("button", { name: /web-ui$/ }).click();
  await expect(project).toHaveText(/web-ui$/);
  const claude = tool(page, "Claude Code");
  await expect(command(page, "Claude Code")).toContainText(
    "claude mcp add --scope project shoherd --",
  );
  await button(page, "Claude Code に登録").click();
  await expect(claude).toContainText("登録済み");

  // ほかのプロジェクトと全体には、登録されない。
  const folder = "work/a-long-folder-name-for-many-clients/another";
  await app.control("account", { folder });
  await app.control("pick", { folder });
  await project.click();
  await choices.getByRole("button", { name: "フォルダを選択…" }).click();
  await expect(project).toHaveText(/another$/);
  await expect(claude).toContainText("未登録");
  await scope.getByRole("button", { name: "全体" }).click();
  await expect(command(page, "Claude Code")).toContainText("--scope user");
  await expect(claude).toContainText("未登録");

  // 戻ると、選んだプロジェクトのままになっている。
  await scope.getByRole("button", { name: "プロジェクト" }).click();
  await expect(project).toHaveText(/another$/);
  await project.click();
  // 長い場所は途中を省き、最後の名前は残す。
  const [start, name] = await choices
    .getByRole("button", { name: /another$/ })
    .locator(".folder-path > span")
    .evaluateAll((parts) => parts.map((part) => part.scrollWidth > part.clientWidth));
  expect([start, name]).toEqual([true, false]);
  await choices.getByRole("button", { name: /web-ui$/ }).click();
  await button(page, "Claude Code から解除").click();
  await expect(claude).toContainText("未登録");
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
  await claude.locator(".provider-head").click();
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
  await expect(t3(page)).toContainText("登録したエージェントから使えます");
});

test("登録できなければ、そのことを伝える", async ({ page, app }) => {
  await app.control("cannot-register");
  await openSettings(page, "MCP");
  await expect(t3(page)).toHaveCount(0);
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
    // コマンドを見ることと、写すことはできる。
    await expect(command(page, "Claude Code")).toBeVisible();
    await expect(button(page, "Claude Code のコマンドをターミナルで実行")).toHaveCount(0);
  });
});
