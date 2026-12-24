import { button, expect, openMenu, row, test, titles } from "./app";

test("一覧に状態と概要が出て、秘密情報は伏せられる", async ({ page }) => {
  await expect(page.locator(".session-item")).toHaveCount(13);
  await expect(row(page, "run")).toContainText("pnpm test --token ***");
  await expect(row(page, "c1")).toContainText("衝突警告 · テストを追加 と同じ作業ツリーを変更中");
  await expect(row(page, "wait")).toContainText("「既存のデータも移しますか？」");
  await expect(row(page, "t3")).toContainText("委譲 3件中1件完了");
  await expect(row(page, "orphan")).toContainText("PID 42 node server.js");
  await expect(page.locator("body")).not.toContainText("abc123");
});

test("状態とツールで絞り込める", async ({ page }) => {
  await page.locator(".state-tab", { hasText: "衝突警告" }).click();
  expect((await titles(page)).sort()).toEqual(["テストを追加", "型定義を整理"]);
  await page.locator(".state-tab", { hasText: "すべて" }).click();
  await page.getByLabel("ツール").selectOption("ChatGPT");
  expect(await titles(page)).toEqual(["検索の結果を絞り込む"]);
  await page.locator(".state-tab", { hasText: "中断" }).click();
  await expect(page.getByText("該当するセッションはありません。")).toBeVisible();
});

test("状態順は、応答なしの次に衝突警告が来る。選んだ順は開き直しても残る", async ({ page }) => {
  await page.getByLabel("並び替え").selectOption("状態順");
  const statuses = () =>
    page
      .locator(".session-item")
      .evaluateAll((items) =>
        items.map((item) =>
          item.querySelector(".conflict-note") ? "衝突" : item.querySelector(".state")?.textContent,
        ),
      );
  const expected = [
    ...["完了", "完了", "完了", "停止", "進行中", "進行中", "入力待ち", "応答なし"],
    ...["衝突", "衝突", "制限中", "プロセス残留", "中断"],
  ];
  await expect.poll(statuses).toEqual(expected);
  await page.reload();
  await expect.poll(statuses).toEqual(expected);
});

test("長押しで並べ替えると手動になり、開き直しても残る", async ({ page, app }) => {
  const before = await titles(page);
  const from = (await row(page, "files").locator(".summary").boundingBox())!;
  const to = (await row(page, "c1").boundingBox())!;
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await expect(row(page, "files")).toHaveClass(/lifted/);
  await page.mouse.move(to.x + 200, to.y + to.height - 6, { steps: 8 });
  await page.mouse.up();
  await expect(page.locator(".toast")).toContainText("手動");
  const after = await titles(page);
  expect(after).not.toEqual(before);
  expect(after.indexOf("調査結果をまとめて")).toBe(after.indexOf("型定義を整理") + 1);
  // 離したときのクリックで、元のツールを開かない。
  expect((await app.control("state")).opened).toEqual([]);
  await page.reload();
  await expect.poll(() => titles(page)).toEqual(after);
});

test("すぐ離すと並べ替えず、元のツールを開く", async ({ page, app }) => {
  await row(page, "t3").locator(".session-title").click();
  await expect.poll(async () => (await app.control("state")).opened.length).toBe(1);
  await expect(page.getByLabel("並び替え")).toHaveValue("recent");
});

test("グリッドの列数は、開き直しても残る", async ({ page }) => {
  await button(page, "グリッド表示").click();
  await page.getByLabel("1行に並べる数").selectOption("3");
  const columns = () =>
    page
      .locator(".session-grid")
      .first()
      .evaluate((grid) => getComputedStyle(grid).gridTemplateColumns.split(" ").length);
  expect(await columns()).toBe(3);
  await page.reload();
  await row(page, "run").waitFor();
  expect(await columns()).toBe(3);
});

test("監視対象から外して元に戻せる。外した状態は起動し直しても残る", async ({ page, app }) => {
  await openMenu(page, "stop");
  await button(page, "監視対象から外す").click();
  await expect(row(page, "stop")).toHaveCount(0);
  await page.locator(".toast").getByRole("button", { name: "元に戻す" }).click();
  await expect(row(page, "stop")).toBeVisible();

  await openMenu(page, "stop");
  await button(page, "監視対象から外す").click();
  await expect(row(page, "stop")).toHaveCount(0);
  await app.control("restart");
  await page.reload();
  await expect(page.locator(".session-item")).toHaveCount(12);
  await page.getByRole("button", { name: "監視対象外" }).click();
  await button(page, "監視を再開").click();
  await expect(row(page, "stop")).toBeVisible();
});

test("まとめて選び、監視対象から外せる", async ({ page }) => {
  await button(page, "選択").click();
  await row(page, "run").click();
  await row(page, "done").click();
  await expect(page.getByText("2件を選択中")).toBeVisible();
  await button(page, "2件を監視対象外にする").click();
  await expect(page.locator(".session-item")).toHaveCount(11);
  await expect(page.locator(".select-bar")).toHaveCount(0);
});

test("完了すると印が付いて上へ動き、通知と音が1回だけ出る", async ({ page, app }) => {
  await page.getByLabel("並び替え").selectOption("状態順");
  await app.control("complete", { session: "run" });
  await expect(row(page, "run")).toContainText("直しました。");
  await expect(row(page, "run").locator(".state")).toContainText("完了");
  expect((await titles(page))[0]).toBe("一覧の並べ替えを修正");
  await expect(page.locator(".state-tab", { hasText: "完了" })).toContainText("未確認 1");
  await page.waitForTimeout(1500);
  const { notified, sounds } = await app.control("state");
  expect(notified.filter(([, body]) => body.includes("一覧の並べ替えを修正"))).toHaveLength(1);
  expect(sounds).toBe(1);

  // 起動したターミナルを特定できないので、案内が出る。
  await row(page, "run").locator(".session-title").click();
  await expect(page.getByRole("dialog", { name: "元のツールを特定できません" })).toBeVisible();
  await expect(page.locator(".state-tab", { hasText: "完了" })).not.toContainText("未確認");
});

test("新しく始まったセッションが一覧に加わる", async ({ page, app }) => {
  await app.control("add", { session: "new", repo: "new-app" });
  await expect(row(page, "new")).toContainText("進行中");
  await expect(row(page, "new")).toContainText("new-app");
});

// シグナルは偽の実行部品が記録するだけで、どのプロセスも終わらない。
test("終了の確認には対象のプロセスが出て、取り消すと何も送らない", async ({ page, app }) => {
  await openMenu(page, "run");
  await button(page, "プロセスを終了する").click();
  const dialog = page.getByRole("dialog", { name: "プロセスを終了しますか？" });
  await expect(dialog).toContainText("10 claude");
  await expect(dialog).toContainText('11 zsh -c "pnpm test"');
  await expect(button(page, "キャンセル")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect((await app.control("state")).signals).toEqual([]);
});

test("終わらないプロセスが残ると、強制終了を選べる", async ({ page, app }) => {
  await app.control("stubborn", { pid: 11 });
  await openMenu(page, "run");
  await button(page, "プロセスを終了する").click();
  await button(page, "終了する").click();
  await expect(page.getByRole("alert")).toContainText("1 件のプロセスが終わっていません。");
  await button(page, "強制終了").click();
  await expect(page.locator(".toast")).toContainText("プロセスを終了しました");
  const { signals } = await app.control("state");
  expect(signals.filter(([, force]) => force)).toEqual([[11, true]]);
  expect(new Set(signals.map(([pid]) => pid))).toEqual(new Set([10, 11]));
});

test("アプリと共有するプロセスは終了できない", async ({ page }) => {
  const shared = page.locator(".session-item", { hasText: "検索の結果を絞り込む" });
  await shared.hover();
  await shared.locator(".session-more").click();
  const item = page.getByRole("button", { name: "プロセスを終了する" });
  await expect(item).toBeDisabled();
  await expect(item).toContainText("元のアプリで停止してください");
});

test("作業フォルダをターミナルで開ける", async ({ page, app }) => {
  await row(page, "run").locator(".ws-tag").click();
  await button(page, "ターミナルで開く").click();
  await expect
    .poll(async () => (await app.control("state")).opened.join())
    .toMatch(/web-ui.*Terminal|Terminal.*web-ui/);
});

test.describe("狭い画面", () => {
  test.use({ viewport: { width: 390, height: 800 } });
  test("横にはみ出さない", async ({ page }) => {
    await row(page, "run").waitFor();
    for (const name of ["セッション", "ストレージ", "会話メモリ", "会話履歴", "設定"]) {
      await button(page, name).click();
      await page.waitForTimeout(300);
      const width = await page.evaluate(() => document.documentElement.scrollWidth);
      expect(width, name).toBe(390);
    }
  });
});
