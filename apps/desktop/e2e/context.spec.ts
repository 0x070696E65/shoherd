import { readFileSync } from "node:fs";
import type { Locator, Page } from "@playwright/test";
import { button, expect, row, test } from "./app";

const panel = (page: Page) => page.locator(".context-panel");
const part = (page: Page, name: string) =>
  panel(page).getByRole("button", { name: new RegExp(`^${name}`) });
const expand = (page: Page, id: string) => row(page, id).locator(".session-title").click();

test("行を押すと、送られている内容が項目ごとに開き、もう一度押すと閉じる", async ({
  page,
  app,
}) => {
  await expand(page, "run");
  await expect(panel(page).locator(".context-name")).toHaveText([
    /^要約.* の圧縮$/,
    "システムプロンプト",
    "ツールの定義2 件",
    "指示ファイル",
    "スキルと追加の指示",
    "途中で足された文",
    "ツールの実行結果2 件",
    "メッセージ1 件 · 本文は出しません",
    "過去の要約",
  ]);
  // 説明は、名前の右に左端を揃えて並べる。
  const hints = panel(page).locator(".context-hint:not(:empty)");
  await expect(hints).toHaveCount(4);
  const lefts = await hints.evaluateAll((all) =>
    all.map((one) => one.getBoundingClientRect().left),
  );
  expect(new Set(lefts).size).toBe(1);
  // 量は、行の経過時間やトークン数と右端を揃える。
  const right = async (area: Locator) => {
    const box = (await area.boundingBox())!;
    return box.x + box.width;
  };
  expect(await right(panel(page).locator(".context-size").first())).toBeCloseTo(
    await right(row(page, "run").locator(".metrics")),
    0,
  );
  // 始めは、どれも閉じている。
  await expect(panel(page).locator("pre")).toHaveCount(0);
  await part(page, "要約").click();
  await expect(panel(page).locator("pre")).toHaveText([/^一覧の表示が終わった。/]);
  await part(page, "要約").click();
  await expect(panel(page)).toContainText("合計 42k tokens · 項目ごとの量は目安");
  // もう送られていないものには、量を出さない。
  await expect(panel(page).locator(".context-size").last()).toHaveText("");

  await part(page, "指示ファイル").click();
  await expect(panel(page)).toContainText("~/web-ui/CLAUDE.md");
  await expect(panel(page)).toContainText("変更したら確認する");

  await part(page, "ツールの実行結果").click();
  await expect(panel(page).getByText("pnpm test --token ***")).toBeVisible();
  await part(page, "Read: ").click();
  await expect(panel(page)).toContainText("長いので途中まで");

  // 過去の要約は、圧縮した時刻だけを並べる。
  await part(page, "過去の要約").click();
  const past = panel(page).locator(".context-entry", { hasNot: page.locator("span") });
  await expect(past).toHaveText([/^\d{2}:\d{2}:\d{2}$/]);
  await past.click();
  await expect(panel(page)).toContainText("一覧の表示を作り始めた。");

  // 開けるのは1つだけ。
  await expand(page, "wait");
  await expect(panel(page)).toHaveCount(1);
  await expect(row(page, "run").locator(".session-title")).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await expand(page, "wait");
  await expect(panel(page)).toHaveCount(0);
  expect((await app.control("state")).opened).toEqual([]);
});

test("コンテキストはエディタで、セッションは元のツールで開く", async ({ page, app }) => {
  const opened = async () => (await app.control("state")).opened;
  await expand(page, "run");
  await button(page, "コンテキストを開く").click();
  await expect.poll(opened).toEqual([expect.stringMatching(/^Text\(".*web-ui-run\.md"\)$/)]);
  const [file] = (await opened())[0].match(/\/.*\.md/)!;
  expect(readFileSync(file, "utf8")).toContain("一覧の表示を作り始めた。");

  await expand(page, "t3");
  await button(page, "セッションを開く").click();
  await expect.poll(async () => (await opened()).at(-1)).toBe('Url("t3code://threads/env-1/t")');
});

test("会話が進むと更新のアイコンが目立ち、押すと読み直す。未確認の点は残る", async ({
  page,
  app,
}) => {
  await expand(page, "run");
  await expect(panel(page)).toContainText("メッセージ1 件");
  await part(page, "要約").click();
  const refresh = button(page, "更新");
  await expect(refresh).not.toHaveClass(/old/);
  await app.control("complete", { session: "run" });
  await expect(refresh).toHaveClass(/old/);
  await refresh.click();
  await expect(refresh).not.toHaveClass(/old/);
  await expect(part(page, "要約")).toHaveAttribute("aria-expanded", "true");
  await expect(row(page, "run").locator(".unread")).toBeVisible();
});

test("読めないものは、そのことを示す", async ({ page }) => {
  await row(page, "00000000-0000-0000-0000-000000000001").locator(".session-title").click();
  await part(page, "要約").click();
  await expect(panel(page)).toContainText("暗号化されていて読めません");
  await expect(panel(page)).toContainText("ツールの定義記録にありません");
  await expect(panel(page)).toContainText("合計 83k / 272k tokens");

  await expand(page, "grok");
  await expect(panel(page)).toContainText("Grok CLI のコンテキストは、まだ表示できません");
  await expect(panel(page).getByRole("button")).toHaveText(["セッションを開く"]);
});

test("グリッドでは、カードの段の下に一覧の幅で開く。選択中は閉じる", async ({ page }) => {
  await button(page, "グリッド表示").click();
  await expand(page, "run");
  const boxes = async () => ({
    card: (await row(page, "run").boundingBox())!,
    panel: (await panel(page).boundingBox())!,
    grid: (await page.locator(".session-grid").first().boundingBox())!,
  });
  await expect(button(page, "コンテキストを開く")).toBeVisible();
  const { card, panel: opened, grid } = await boxes();
  expect(opened.y).toBeCloseTo(card.y + card.height + 10, 0);
  expect(opened.width).toBeGreaterThan(grid.width - 60);
  // 開いた段にも、すき間なくカードが並ぶ。
  const tops = await page
    .locator(".session-item")
    .evaluateAll((items) => items.map((item) => item.getBoundingClientRect().top));
  expect(tops.filter((top) => Math.abs(top - card.y) < 1)).toHaveLength(4);

  await button(page, "選択").click();
  await expect(panel(page)).toHaveCount(0);
  await row(page, "run").click();
  await expect(page.getByText("1件を選択中")).toBeVisible();
});

test.describe("狭い画面", () => {
  test.use({ viewport: { width: 360, height: 760 } });
  test("コンテキストを開いても、横にはみ出さない", async ({ page }) => {
    await expand(page, "run");
    await part(page, "ツールの実行結果").click();
    await part(page, "Read: ").click();
    await expect(button(page, "コンテキストを開く")).toBeAttached();
    const list = page.locator(".session-list");
    expect(await list.evaluate((area) => area.scrollWidth - area.clientWidth)).toBe(0);
    const parts = page.locator(".context-parts");
    expect(await parts.evaluate((area) => area.scrollWidth - area.clientWidth)).toBe(0);
  });
});
