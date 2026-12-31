import type { Page } from "@playwright/test";
import { button, expect, openMenu, openTools, pickTool, row, tell, test, titles } from "./app";

test("画面の切り替えは、セッション、会話履歴、エージェントメモリ、ストレージの順に並ぶ", async ({
  page,
}) => {
  await expect(page.locator(".app-nav .tabs .tab")).toHaveText([
    ...["セッション", "会話履歴", "エージェントメモリ", "ストレージ"],
  ]);
});

test("ヘッダーの左は、閉じるなどのボタンが重なるウィンドウでだけ空ける", async ({ page }) => {
  const left = async () => (await page.locator(".brand").boundingBox())!.x;
  const mark = (name: string) =>
    page.evaluate((one) => document.documentElement.classList.toggle(one), name);
  for (const [width, inset, room] of [
    [1100, 20, 100],
    [400, 12, 100],
  ]) {
    await page.setViewportSize({ width, height: 600 });
    expect(await left()).toBe(inset);
    await mark("window-buttons");
    expect(await left()).toBe(room);
    // 全画面にすると、ボタンが消える。
    await mark("fullscreen");
    expect(await left()).toBe(inset);
    await mark("fullscreen");
    await mark("window-buttons");
  }
});

test("一覧に状態と概要が出て、秘密情報は伏せられる", async ({ page }) => {
  await expect(page.locator(".session-item")).toHaveCount(15);
  await expect(row(page, "run")).toContainText("pnpm test --token ***");
  await expect(row(page, "c1")).toContainText("衝突警告 テストを追加 と同じ作業ツリーを変更中");
  await expect(row(page, "wait")).toContainText("「既存のデータも移しますか？」");
  const delegated = row(page, "t3").getByRole("img", { name: "委譲 3件中1件完了" });
  await expect(delegated).toHaveText("1/3");
  await expect(row(page, "orphan")).toContainText("PID 42 node server.js");
  await expect(page.locator("body")).not.toContainText("abc123");
});

test("ツールは、入っているアプリのアイコンで示し、なければ頭文字と名前を出す", async ({ page }) => {
  const icon = page.getByTitle("ChatGPT で開く").locator("img");
  await expect(icon).toBeVisible();
  // CSP に止められると、枠だけになる。
  expect(await icon.evaluate((image: HTMLImageElement) => image.naturalWidth)).toBe(32);
  const letter = row(page, "t3").locator(".source-open");
  await expect(letter).toHaveText("T");
  await expect(letter).toHaveAttribute("title", "T3 Code で開く");
  await expect(letter.locator("img")).toHaveCount(0);
  await expect(row(page, "t3").locator(".source-name")).toHaveText("T3 Code");
  await expect(row(page, "u1").locator(".source-name")).toHaveCount(0);
});

test("グリッドで選択していても、状態はツールのアイコンと同じ段に出る", async ({ page }) => {
  await button(page, "グリッド表示").click();
  await button(page, "選択").click();
  const icon = (await row(page, "run").locator(".source-open").boundingBox())!;
  const state = (await row(page, "run").locator(".state").boundingBox())!;
  expect(state.y).toBeGreaterThanOrEqual(icon.y - 1);
  expect(state.y + state.height).toBeLessThanOrEqual(icon.y + icon.height + 1);
});

test("CPU とメモリに合わせると、何の値かを吹き出しで示す", async ({ page }) => {
  const tip = page.getByRole("tooltip");
  await row(page, "run").locator(".metric.memory").hover();
  await expect(tip).toContainText("メモリ使用量");
  await expect(tip).toContainText("このセッションと子プロセスの合計");
  await page.locator(".group-usage .metric.cpu").hover();
  await expect(tip).toHaveCount(1);
  await expect(tip).toContainText("PC 全体（10 コア）では");
  // 合計は、行と同じ単位で出す。
  await expect(page.locator(".group-usage .metric.memory")).toHaveText(/^[\d.]+ (MB|GB)$/);
  await page.locator(".group-usage .metric.memory").hover();
  await expect(tip).toContainText("PC 全体のメモリ 32.0 GB のうち");
  const box = (await tip.boundingBox())!;
  expect(box.x + box.width).toBeLessThanOrEqual(1100);
  await page.mouse.move(5, 5);
  await expect(tip).toHaveCount(0);
});

test("状態とツールで絞り込める", async ({ page }) => {
  await page.locator(".state-tab", { hasText: "衝突警告" }).click();
  expect((await titles(page)).sort()).toEqual(["テストを追加", "型定義を整理"]);
  await page.locator(".state-tab", { hasText: "すべて" }).click();
  await pickTool(page, "ChatGPT");
  expect(await titles(page)).toEqual(["検索の結果を絞り込む"]);
  await page.locator(".state-tab", { hasText: "中断" }).click();
  await expect(page.getByText("該当するセッションはありません。")).toBeVisible();
});

test("ツールは最初からすべて選んであり、チェックを外したものを一覧から除く", async ({ page }) => {
  const filter = page.getByRole("button", { name: /^ツール: / });
  const count = page.locator(".session-count");
  const total = Number(await count.textContent());
  await expect(filter).toHaveText("全ツール");
  const menu = await openTools(page);
  const boxes = menu.getByRole("checkbox");
  await expect(boxes).toHaveCount(process.platform === "darwin" ? 13 : 12);
  expect(
    await boxes.evaluateAll((all: HTMLInputElement[]) => all.every((box) => box.checked)),
  ).toBe(true);

  // 続けて外せるよう、押しても閉じない。
  await menu.getByLabel("Grok").uncheck();
  await menu.getByLabel("ChatGPT").uncheck();
  await expect(count).toHaveText(String(total - 2));
  await expect(menu.getByLabel("全ツール")).toBeChecked({ indeterminate: true });
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(row(page, "grok")).toHaveCount(0);

  // 選んだ内容は、開き直しても残る。
  await page.reload();
  await expect(count).toHaveText(String(total - 2));
  await expect(filter).toHaveText(process.platform === "darwin" ? "ツール 10/12" : "ツール 9/11");
  await openTools(page);
  await menu.getByLabel("全ツール").check();
  await expect(count).toHaveText(String(total));

  // すべて外すと何も出ず、1つ選ぶとそのツールだけになる。
  await menu.getByLabel("全ツール").uncheck();
  await expect(page.getByText("該当するセッションはありません。")).toBeVisible();
  await menu.getByLabel("Grok").check();
  await expect(menu.getByLabel("T3 Code")).toBeChecked();
  await expect(menu.getByLabel("Codex")).not.toBeChecked();
  await expect(filter).toHaveText("Grok");
  await expect(count).toHaveText("1");

  // どちらの欄も1つに絞ると、2つの名前を並べる。
  for (const app of await menu.getByRole("group").last().getByRole("checkbox").all()) {
    await app.uncheck();
  }
  await menu.getByLabel("T3 Code").check();
  await expect(filter).toHaveText("Grok T3 Code");
  await expect(filter).toHaveAccessibleName("ツール: Grok | T3 Code");
});

test("agy の承認待ちを示し、使っている間は会話を移さない", async ({ page }) => {
  const agy = row(page, "00000000-0000-0000-0000-0000000000a9");
  await pickTool(page, "agy");
  expect(await titles(page)).toEqual(["検索の速さを計測"]);
  await expect(agy).toContainText("cargo bench");
  await expect(agy.locator(".source-open")).toHaveAttribute("title", /^agy/);
  await agy.hover();
  await agy.locator(".session-more").click();
  await expect(button(page, "プロセスを終了する")).toBeVisible();
  await button(page, "削除").click();
  const dialog = page.getByRole("dialog", { name: "削除しますか？" });
  await expect(dialog).toContainText("使用中の可能性があるため、会話 1 件は削除できません");
  await expect(dialog).not.toContainText("再開できなくなります");
  await page.keyboard.press("Escape");
  await pickTool(page, "Antigravity");
  await expect(page.getByText("該当するセッションはありません。")).toBeVisible();
});

test("終わった Grok の会話は、アイコンを押すとターミナルで続きから開く", async ({ page, app }) => {
  await pickTool(page, "Grok");
  expect(await titles(page)).toEqual(["テストの重複を整理"]);
  await row(page, "grok").getByTitle("Grok CLI で開く").click();
  await expect
    .poll(async () => (await app.control("state")).opened)
    .toEqual([expect.stringMatching(/^Run .*"grok", "--resume", "grok"/)]);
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
    ...["完了", "完了", "完了", "完了", "停止", "進行中", "進行中", "入力待ち", "入力待ち"],
    ...["応答なし", "衝突", "衝突", "制限中", "プロセス残留", "中断"],
  ];
  await expect.poll(statuses).toEqual(expected);
  await page.reload();
  await expect.poll(statuses).toEqual(expected);
});

/** 並んでいる行の、稼働中かどうか */
const activeRows = (page: Page) =>
  page
    .locator(".session-item")
    .evaluateAll((items) => items.map((item) => !item.matches(".completed, .stopped")));
const ACTIVE_FIRST = [...Array(10).fill(true), ...Array(5).fill(false)];

test("長押しで並べ替えると手動になり、開き直しても残る", async ({ page, app }) => {
  await row(page, "run").waitFor();
  expect(await activeRows(page)).not.toEqual(ACTIVE_FIRST);
  const from = (await row(page, "run").locator(".summary").boundingBox())!;
  const to = (await row(page, "c1").boundingBox())!;
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await expect(row(page, "run")).toHaveClass(/lifted/);
  await page.mouse.move(to.x + 200, to.y + to.height - 6, { steps: 8 });
  await page.mouse.up();
  await expect(page.locator(".toast")).toContainText("手動");
  const after = await titles(page);
  expect(after.indexOf("一覧の並べ替えを修正")).toBeGreaterThan(after.indexOf("型定義を整理"));
  // 稼働中の行は上にまとまる。
  expect(await activeRows(page)).toEqual(ACTIVE_FIRST);
  // 離したときのクリックで、行を開かない。
  await expect(page.locator(".session-detail")).toHaveCount(0);
  expect((await app.control("state")).opened).toEqual([]);
  await page.reload();
  await expect.poll(() => titles(page)).toEqual(after);
});

test("手動では、終わった行を動かしても、稼働中の行の上には出ない", async ({ page }) => {
  await button(page, "閉じる").click();
  await page.getByLabel("並び替え").selectOption("手動");
  await expect.poll(() => activeRows(page)).toEqual(ACTIVE_FIRST);
  await page.setViewportSize({ width: 1100, height: 1500 });
  const last = page.locator(".session-item").last();
  const name = (await last.locator(".session-title").textContent())!;
  const from = (await last.locator(".summary").boundingBox())!;
  const to = (await page.locator(".session-item").first().boundingBox())!;
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await expect(last).toHaveClass(/lifted/);
  await page.mouse.move(to.x + 200, to.y + 5, { steps: 8 });
  // 離す前から、離した後と同じ並びを見せる。
  await expect.poll(async () => (await titles(page)).indexOf(name)).toBe(10);
  const shown = await titles(page);
  await page.mouse.up();
  await expect(page.locator(".lifted")).toHaveCount(0);
  expect(await titles(page)).toEqual(shown);
  expect(await activeRows(page)).toEqual(ACTIVE_FIRST);
});

test("指示を送ってから何か出すまでは「考え中」と出す", async ({ page, app }) => {
  await row(page, "stop").waitFor();
  await app.control("prompt", { session: "stop", repo: "api-server" });
  await expect(row(page, "stop").locator(".summary")).toHaveText("考え中");
});

test("手動では、動き出した行が一番上に移り、終わっても元の位置に戻らない", async ({
  page,
  app,
}) => {
  await page.getByLabel("並び替え").selectOption("手動");
  await expect.poll(() => activeRows(page)).toEqual(ACTIVE_FIRST);
  const stopped = "ログ出力を整理";
  const place = async (name: string) => (await titles(page)).indexOf(name);
  const before = await place(stopped);
  expect(before).toBeGreaterThan(10);
  await app.control("prompt", { session: "stop", repo: "api-server" });
  await expect.poll(() => place(stopped)).toBe(0);
  // 終わると、稼働中の10件のすぐ下に残る。
  await app.control("complete", { session: "stop", repo: "api-server" });
  await expect.poll(() => place(stopped)).toBe(10);

  // 一覧を見ていない間に動いて終わったものも、上に移る。
  await button(page, "設定").click();
  await app.control("prompt", { session: "files" });
  await app.control("complete", { session: "files" });
  await button(page, "セッション").click();
  await expect.poll(() => place("調査結果をまとめて")).toBe(10);
  expect(await place(stopped)).toBe(11);
  const after = await titles(page);
  await page.reload();
  await expect.poll(() => titles(page)).toEqual(after);
});

test("並べ替えの途中で Esc を押すと、元に戻る", async ({ page, app }) => {
  await row(page, "files").waitFor();
  const before = await titles(page);
  const from = (await row(page, "files").locator(".summary").boundingBox())!;
  const to = (await row(page, "c1").boundingBox())!;
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await expect(row(page, "files")).toHaveClass(/lifted/);
  await page.mouse.move(to.x + 200, to.y + to.height - 6, { steps: 8 });
  await expect.poll(() => titles(page)).not.toEqual(before);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect.poll(() => titles(page)).toEqual(before);
  await expect(page.getByLabel("並び替え")).toHaveValue("recent");
  expect((await app.control("state")).opened).toEqual([]);
});

test("グリッドでも並べ替えられる", async ({ page }) => {
  await button(page, "グリッド表示").click();
  await page.getByLabel("並び替え").selectOption("手動");
  await expect.poll(() => activeRows(page)).toEqual(ACTIVE_FIRST);
  const from = (await row(page, "run").locator(".summary").boundingBox())!;
  const to = (await row(page, "c1").boundingBox())!;
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await expect(row(page, "run")).toHaveClass(/lifted/);
  await page.mouse.move(to.x + to.width - 10, to.y + 30, { steps: 8 });
  await page.mouse.up();
  const after = await titles(page);
  expect(after.indexOf("一覧の並べ替えを修正")).toBe(after.indexOf("型定義を整理") + 1);
});

const scrolled = (page: Page) => page.locator(".session-list").evaluate((list) => list.scrollTop);

test("スクロールするのは一覧だけで、ヘッダーと絞り込みの列は動かない", async ({ page }) => {
  await button(page, "閉じる").click();
  const head = page.locator(".session-head");
  const list = page.locator(".session-list");
  for (const [width, height] of [
    [1100, 420],
    [400, 500],
  ]) {
    await page.setViewportSize({ width, height });
    const nav = (await page.locator(".app-nav").boundingBox())!;
    const top = (await list.boundingBox())!;
    await page.mouse.move(top.x + 100, top.y + 100);
    await page.mouse.wheel(0, 300);
    await expect.poll(() => scrolled(page)).toBeGreaterThan(100);
    const { y, height: tall } = (await head.boundingBox())!;
    expect(y).toBeCloseTo(nav.height, 0);
    // スクロールバーは一覧の右端だけに出て、ヘッダーと絞り込みの列にはかからない。
    expect((await list.boundingBox())!.y).toBeCloseTo(y + tall, 0);
    for (const outer of ["html", "main"]) {
      const over = (item: Element) => item.scrollHeight - item.clientHeight;
      expect(await page.locator(outer).evaluate(over), outer).toBe(0);
    }
    // 絞り込むと、一覧の先頭に戻る。
    await page.locator(".state-tab", { hasText: "完了" }).click();
    await expect.poll(() => scrolled(page)).toBe(0);
    await page.locator(".state-tab", { hasText: "すべて" }).click();
  }
});

test("並べ替えの間、画面の端で止めていてもスクロールする", async ({ page }) => {
  await button(page, "閉じる").click();
  await page.setViewportSize({ width: 1100, height: 420 });
  const limit = await page
    .locator(".session-list")
    .evaluate((list) => list.scrollHeight - list.clientHeight);
  const from = (await page.locator(".session-item").first().locator(".summary").boundingBox())!;
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await expect(page.locator(".lifted")).toHaveCount(1);
  await page.mouse.move(from.x + 5, 410, { steps: 5 });
  await expect.poll(() => scrolled(page)).toBeGreaterThanOrEqual(limit - 1);
  // 終わりの先へは行かない。行ってもすぐに戻るため、しばらく見て、いちばん先の位置で確かめる。
  const furthest = await page.locator(".session-list").evaluate(async (list) => {
    let top = list.scrollTop;
    list.addEventListener("scroll", () => (top = Math.max(top, list.scrollTop)));
    await new Promise((resolve) => setTimeout(resolve, 500));
    return top;
  });
  expect(furthest).toBeLessThanOrEqual(limit);
  // 上へは、固定した操作の列の近くで戻る。
  const head = (await page.locator(".session-head").boundingBox())!;
  await page.mouse.move(from.x + 5, head.y + head.height + 10, { steps: 5 });
  await expect.poll(() => scrolled(page)).toBe(0);
  await page.mouse.up();
  await expect(page.getByLabel("並び替え")).toHaveValue("manual");
});

test("文字をなぞって選択でき、行も元のツールも開かない", async ({ page, app }) => {
  await row(page, "t3").scrollIntoViewIfNeeded();
  const title = (await row(page, "t3").locator(".session-title").boundingBox())!;
  await page.mouse.move(title.x + 1, title.y + title.height / 2);
  await page.mouse.down();
  await page.mouse.move(title.x + title.width - 1, title.y + title.height / 2, { steps: 4 });
  await page.mouse.up();
  expect((await page.evaluate(() => String(getSelection()))).length).toBeGreaterThan(2);
  await expect(page.locator(".session-detail")).toHaveCount(0);
  expect((await app.control("state")).opened).toEqual([]);
});

test("Control を押しながらのクリックでは、並べ替えを始めない", async ({ page }) => {
  const from = (await row(page, "files").locator(".summary").boundingBox())!;
  await page.keyboard.down("Control");
  await page.mouse.move(from.x + 5, from.y + 5);
  await page.mouse.down();
  await page.waitForTimeout(500);
  await expect(page.locator(".lifted")).toHaveCount(0);
  await page.mouse.up();
  await page.keyboard.up("Control");
});

test("キーボードだけで開け、閉じるとフォーカスが元の場所に戻る", async ({ page, app }) => {
  const arrow = row(page, "t3").locator(".session-chevron");
  await arrow.focus();
  await page.keyboard.press("Enter");
  await expect(arrow).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Enter");
  await expect(arrow).toHaveAttribute("aria-expanded", "false");
  for (const [count, place] of [".ws-tag", ".session-title"].entries()) {
    await row(page, "t3").locator(place).focus();
    await page.keyboard.press("Enter");
    await expect.poll(async () => (await app.control("state")).opened.length).toBe(count + 1);
  }

  const more = row(page, "run").locator(".session-more");
  await more.focus();
  await page.keyboard.press("Enter");
  await expect(button(page, "元のツールで開く")).toBeFocused();
  await expect(button(page, "元のツールで開く")).toHaveCSS("outline-style", "solid");
  await page.keyboard.press("Escape");
  await expect(more).toBeFocused();
  await page.keyboard.press("Enter");
  await button(page, "プロセスを終了する").press("Enter");
  await expect(button(page, "キャンセル")).toBeFocused();
  await expect(button(page, "キャンセル")).toHaveCSS("outline-style", "solid");
  await page.keyboard.press("Escape");
  await expect(more).toBeFocused();
});

test("パス、作業名、サマリー、ツールのアイコンは、元のツールのセッションを開く", async ({
  page,
  app,
}) => {
  // アプリを前に出すだけでなく、そのスレッドを開く。
  const thread = 'Url("t3code://threads/env-1/t")';
  for (const [count, place] of [
    ".ws-tag",
    ".session-title",
    ".summary",
    ".source-open",
  ].entries()) {
    await row(page, "t3").locator(place).click();
    await expect
      .poll(async () => (await app.control("state")).opened)
      .toEqual(Array(count + 1).fill(thread));
  }
  await expect(page.locator(".session-detail")).toHaveCount(0);
  await expect(page.getByLabel("並び替え")).toHaveValue("recent");
});

test("すぐ離すと並べ替えず、行を開く", async ({ page }) => {
  // サマリーの右の、文字のない所を押す。
  const { width, height } = (await row(page, "t3").locator(".work").boundingBox())!;
  await row(page, "t3")
    .locator(".work")
    .click({ position: { x: width - 2, y: height - 2 } });
  await expect(page.locator(".session-detail")).toBeVisible();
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
  await expect(page.locator(".session-item")).toHaveCount(14);
  await page.getByRole("button", { name: "監視対象外" }).click();
  // 監視中の行と同じように並び、開いたりメニューを使ったりできる。
  await expect(row(page, "stop").locator(".state")).toHaveText("監視対象外");
  await row(page, "stop").locator(".session-chevron").click();
  await expect(page.locator(".session-detail")).toHaveCount(1);
  await row(page, "stop").locator(".session-chevron").click();
  await openMenu(page, "stop");
  await expect(button(page, "監視対象から外す")).toHaveCount(0);
  await button(page, "監視を再開").click();
  await expect(page.getByRole("button", { name: "監視対象外" })).toHaveCount(0);
  await expect(row(page, "stop")).toBeVisible();
});

test("監視対象外の行は、並べ替えも選択もできない", async ({ page }) => {
  await openMenu(page, "run");
  await button(page, "監視対象から外す").click();
  await page.getByRole("button", { name: "監視対象外" }).click();
  const place = (await row(page, "run").locator(".metrics").boundingBox())!;
  await page.mouse.move(place.x + 5, place.y + 5);
  await page.mouse.down();
  await page.waitForTimeout(500);
  await expect(page.locator(".lifted")).toHaveCount(0);
  await page.mouse.up();

  await button(page, "選択").click();
  await expect(row(page, "run").locator(".select-box")).toHaveCount(0);
  await button(page, "すべて選択").click();
  await expect(page.getByText("14件を選択中")).toBeVisible();
  await row(page, "run").click({ force: true });
  await expect(page.getByText("14件を選択中")).toBeVisible();
});

test("まとめて選び、監視対象から外せる", async ({ page }) => {
  await button(page, "選択").click();
  await row(page, "run").click();
  await row(page, "done").click();
  await expect(page.getByText("2件を選択中")).toBeVisible();
  await button(page, "2件を監視対象外にする").click();
  await expect(page.locator(".session-item")).toHaveCount(13);
  await expect(page.locator(".select-bar")).toHaveCount(0);
});

test("状態のタブは、すべて、進行中で始まり、完了で終わる。件数はメニューバーと揃う", async ({
  page,
  app,
}) => {
  const tabs = page.locator(".state-tab");
  await expect(tabs).toHaveText([
    ...[/^すべて/, /^進行中/, /^入力待ち/, /^応答なし/, /^衝突警告/],
    ...[/^制限中/, /^プロセス残留/, /^中断/, /^完了/],
  ]);
  await tabs.nth(1).click();
  // 衝突している2件も、作業は進んでいる。
  await expect(page.locator(".session-item .state")).toHaveText(Array(4).fill("進行中"));
  // 応答なしは、警告にだけ数える。
  expect((await app.control("state")).tray).toContain("進行中 4 | 警告 5");
});

test("絞り込みで見えなくなった行は、選択から外れたままになる", async ({ page }) => {
  await button(page, "選択").click();
  await row(page, "run").click();
  await row(page, "done").click();
  await page.locator(".state-tab", { hasText: "完了" }).click();
  await expect(page.getByText("1件を選択中")).toBeVisible();
  await page.locator(".state-tab", { hasText: "すべて" }).click();
  await expect(page.getByText("1件を選択中")).toBeVisible();
});

test("完了すると印が付いて上へ動き、通知と音が1回だけ出る", async ({ page, app }) => {
  await page.getByLabel("並び替え").selectOption("状態順");
  await app.control("complete", { session: "run" });
  await expect(row(page, "run")).toContainText("直しました。");
  await expect(row(page, "run").locator(".state")).toContainText("完了");
  expect((await titles(page))[0]).toBe("一覧の並べ替えを修正");
  await expect(row(page, "run").locator(".unread")).toBeVisible();
  await page.waitForTimeout(1500);
  const { notified, sounds } = await app.control("state");
  expect(notified.filter(([, body]) => body.includes("一覧の並べ替えを修正"))).toHaveLength(1);
  expect(sounds).toBe(1);

  // 起動したターミナルを特定できないので、案内が出る。
  await row(page, "run").locator(".ws-tag").click();
  await expect(page.getByRole("dialog", { name: "元のツールを特定できません" })).toBeVisible();
  await expect(page.locator(".unread")).toHaveCount(0);
});

test("アプリを開けない環境では、案内を出して確認済みにする", async ({ page, app }) => {
  await app.control("cannot-open");
  await row(page, "t3").locator(".ws-tag").click();
  const dialog = page.getByRole("dialog", { name: "元のツールを開けません" });
  await expect(dialog).toContainText("セッション ID");
});

test("トレイから開いた結果を、どの画面でも受け取る", async ({ page, app }) => {
  await row(page, "run").waitFor();
  await app.control("complete", { session: "run" });
  await expect(page.locator(".unread")).toHaveCount(1);
  await button(page, "ストレージ").click();
  const opened = (error: object | null) =>
    tell(page, "session-opened", { id: "claude-code:run", error });
  await opened(null);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.locator(".unread")).toHaveCount(0);

  await button(page, "設定").click();
  await opened({ kind: "not-found" });
  const guide = page.getByRole("dialog", { name: "元のツールを特定できません" });
  await expect(guide).toContainText("web-ui");
  // ほかのセッションを開けても、案内は残る。
  const refreshed = page.waitForResponse(
    (reply) => reply.request().postDataJSON()?.type === "snapshot",
  );
  await opened(null);
  await (await refreshed).finished();
  await page.evaluate(() => new Promise(requestAnimationFrame));
  await expect(guide).toBeVisible();
  await button(page, "閉じる").click();
  await expect(guide).toHaveCount(0);
});

test("元のアプリを手前に出すと、その行の緑の点だけが消える", async ({ page, app }) => {
  await row(page, "run").waitFor();
  await app.control("add", { session: "code", repo: "new-app", entrypoint: "claude-vscode" });
  await app.control("complete", { session: "run" });
  await app.control("complete", { session: "code", repo: "new-app" });
  await expect(page.locator(".unread")).toHaveCount(2);
  await app.control("front", { app: "com.microsoft.VSCode" });
  await expect(row(page, "code").locator(".unread")).toHaveCount(0);
  await expect(row(page, "run").locator(".unread")).toBeVisible();
});

test("続けて確認しても、未確認の印が戻らない", async ({ page, app }) => {
  await row(page, "run").waitFor();
  await app.control("complete", { session: "run" });
  await app.control("add", { session: "new", repo: "new-app" });
  await app.control("complete", { session: "new", repo: "new-app" });
  await expect(page.locator(".unread")).toHaveCount(2);
  // 1件目の結果が届く前に、2件目を押す。
  await page.evaluate(() => {
    for (const id of ["run", "new"]) {
      document.querySelector<HTMLElement>(`[data-id="claude-code:${id}"] .ws-tag`)?.click();
    }
  });
  await expect(page.locator(".unread")).toHaveCount(0);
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
  await expect(button(page, "キャンセル")).toBeFocused();
  await button(page, "強制終了").click();
  await expect(page.locator(".toast")).toContainText("プロセスを終了しました");
  const { signals } = await app.control("state");
  expect(signals.filter(([, force]) => force)).toEqual([[11, true]]);
  expect(new Set(signals.map(([pid]) => pid))).toEqual(new Set([10, 11]));
  await expect(row(page, "run").locator(".state")).toContainText("停止");
  await expect(row(page, "run").locator(".resource")).toHaveText("プロセス終了");
});

test("「終了する」を続けて押しても、強制終了にはならない", async ({ page, app }) => {
  await app.control("stubborn", { pid: 11 });
  await openMenu(page, "run");
  await button(page, "プロセスを終了する").click();
  await expect(button(page, "終了する")).toBeEnabled();
  const place = (await button(page, "終了する").boundingBox())!;
  const [x, y] = [place.x + place.width / 2, place.y + place.height / 2];
  while (!(await button(page, "強制終了").isVisible())) {
    await page.mouse.click(x, y);
    await page.waitForTimeout(100);
  }
  await page.mouse.dblclick(x, y);
  await expect(button(page, "強制終了")).toBeVisible();
  expect((await app.control("state")).signals.some(([, force]) => force)).toBe(false);
});

test("終了できないセッションのメニューには、終了を出さない", async ({ page }) => {
  const shared = page.locator(".session-item", { hasText: "検索の結果を絞り込む" });
  await shared.hover();
  await shared.locator(".session-more").click();
  await expect(button(page, "監視対象から外す")).toBeVisible();
  await expect(button(page, "プロセスを終了する")).toHaveCount(0);
});

test("使用量と時間は、どの行でも右端が縦に揃う", async ({ page }) => {
  await row(page, "run").waitFor();
  for (const column of [".metric.cpu", ".metric.memory", ".duration"]) {
    const edges = await page
      .locator(`.session-item ${column}`)
      .evaluateAll((items) => items.map((item) => Math.round(item.getBoundingClientRect().right)));
    expect(edges.length).toBeGreaterThan(4);
    expect(new Set(edges).size).toBe(1);
  }
});

test("GPU は、使っている行と見出しに出て、行の高さは変わらない", async ({ page }) => {
  const gpu = page.locator(".session-item .metric.gpu");
  await expect(gpu).toHaveCount(1);
  await expect(row(page, "run").locator(".metric.gpu")).toHaveText("34%");
  await expect(page.locator(".group-usage .metric.gpu")).toHaveText("34%");
  await gpu.hover();
  await expect(page.getByRole("tooltip")).toContainText("GPU を使い切ると 100%");
  // 3段になっても、行の高さを決めるのは作業名の欄のまま。
  const [three, work] = await Promise.all(
    [".resource", ".work"].map((part) => row(page, "run").locator(part).boundingBox()),
  );
  expect(three!.height).toBeLessThanOrEqual(work!.height);
  await page.getByLabel("並び替え").selectOption("gpu");
  await expect(page.locator(".session-item").first()).toHaveAttribute("class", /running/);
  await expect(page.locator(".session-item").first().locator(".metric.gpu")).toBeVisible();
});

test("監視中の見出しに、CPU、GPU、メモリの直近5分の動きを棒で出す", async ({ page }) => {
  const usage = page.locator(".group-usage");
  await expect(usage.locator(".usage-bars")).toHaveCount(3);
  await expect(usage.locator(".usage-bars").first().locator("i")).toHaveCount(15);
  await expect(usage.getByTitle("直近5分の動き").first()).toBeVisible();
  // 絞り込むと合計が変わるので、全部を見ているときだけ出す。
  await pickTool(page, "ChatGPT");
  await expect(usage.locator(".metric.cpu")).toBeVisible();
  await expect(usage.locator(".usage-bars")).toHaveCount(0);
});

/** 行の左端に描かれている色。なければ空 */
const band = (page: Page, id: string) =>
  row(page, id).evaluate((item) => {
    const { backgroundImage } = getComputedStyle(item);
    return backgroundImage === "none" ? "" : backgroundImage.match(/rgb\([^)]*\)/)![0];
  });

test("行のメニューから色を付けられ、起動し直しても残り、外せる", async ({ page, app }) => {
  await openMenu(page, "run");
  const colors = page.getByRole("group", { name: "色" });
  await expect(colors.getByRole("button")).toHaveCount(8);
  await expect(button(page, "なし")).toHaveAttribute("aria-pressed", "true");
  // 続けて別の色を試せる。
  await button(page, "緑").click();
  await expect.poll(() => band(page, "run")).toBe("rgb(79, 174, 98)");
  await button(page, "赤").click();
  await expect.poll(() => band(page, "run")).toBe("rgb(229, 83, 75)");
  await expect(button(page, "赤")).toHaveAttribute("aria-pressed", "true");
  await page.mouse.click(600, 400);
  await expect(colors).toHaveCount(0);
  expect(await band(page, "done")).toBe("");
  expect((await app.control("state")).opened).toEqual([]);

  await app.control("restart");
  await page.reload();
  await row(page, "run").waitFor();
  expect(await band(page, "run")).toBe("rgb(229, 83, 75)");
  await button(page, "グリッド表示").click();
  expect(await band(page, "run")).toBe("rgb(229, 83, 75)");

  await openMenu(page, "run");
  await expect(button(page, "赤")).toHaveAttribute("aria-pressed", "true");
  await button(page, "なし").click();
  await expect.poll(() => band(page, "run")).toBe("");
  await expect(page.getByRole("dialog", { name: "セッションの操作" })).toBeVisible();
});

test("キーボードだけで色を付けられる", async ({ page }) => {
  const more = row(page, "run").locator(".session-more");
  await more.focus();
  await page.keyboard.press("Enter");
  await button(page, "青").press("Enter");
  await expect.poll(() => band(page, "run")).toBe("rgb(76, 141, 240)");
  await page.keyboard.press("Escape");
  await expect(more).toBeFocused();
});

// 確定はしない。移す処理は、偽のゴミ箱を使う Rust のテストで確かめる。
test("行のメニューから会話をゴミ箱に移す前に、対象と影響を確かめられる", async ({ page, app }) => {
  const dialog = page.getByRole("dialog", { name: "削除しますか？" });
  await openMenu(page, "broken");
  await button(page, "削除").click();
  await expect(dialog).toContainText("batch / 依存を更新");
  await expect(dialog).toContainText("ゴミ箱に移します。この会話は再開できなくなります");
  await expect(dialog).not.toContainText("一覧には残ることがあります");
  await expect(button(dialog, "削除")).toBeEnabled();
  // マウスで開いたときは、枠を出さない。Enter を押しても消えないよう、選んでいるのは「キャンセル」。
  await expect(button(page, "キャンセル")).toBeFocused();
  await expect(button(page, "キャンセル")).toHaveCSS("outline-style", "none");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);

  // 使用中なら、理由を出して押せなくする。
  await openMenu(page, "run");
  await button(page, "削除").click();
  await expect(dialog).toContainText("使用中の可能性があるため、会話 1 件は削除できません");
  await expect(button(dialog, "削除")).toBeDisabled();
  await button(page, "キャンセル").click();
  await expect(row(page, "broken")).toBeVisible();
  expect((await app.control("state")).trashed).toEqual([]);
});

test("フォルダのアイコンと行のメニューから、作業フォルダを Finder やターミナルで開ける", async ({
  page,
  app,
}) => {
  await row(page, "run").locator(".ws-folder").click();
  await expect(page.locator(".session-detail")).toHaveCount(0);
  await expect(page.locator(".menu")).toHaveAccessibleName("web-ui");
  // マウスで開いたときは、どの項目にも枠を出さない。
  await expect(button(page, "ターミナルで開く")).toBeFocused();
  await expect(button(page, "ターミナルで開く")).toHaveCSS("outline-style", "none");
  const files = process.platform === "darwin" ? "Finder で開く" : "ファイルマネージャーで開く";
  await button(page, files).click();
  await expect(row(page, "run").locator(".ws-folder")).toHaveCSS("outline-style", "none");
  await expect
    .poll(async () => (await app.control("state")).opened.join())
    .toMatch(/Folder.*web-ui/);
  await openMenu(page, "run");
  await button(page, "ターミナルで開く").click();
  await expect
    .poll(async () => (await app.control("state")).opened.join())
    .toMatch(/web-ui.*Terminal|Terminal.*web-ui/);
});

test.describe("タッチ操作", () => {
  test.use({ hasTouch: true });
  test("長押しして離すとメニューが出るだけで、項目は選ばれない", async ({
    page,
    app,
    context,
    browserName,
  }) => {
    test.skip(browserName !== "chromium", "指の操作を細かく送れるのは Chrome だけ");
    // 画面の下端ではメニューが上にずれ、指を離した位置に項目が重なる。
    const place = (await row(page, "run").locator(".summary").boundingBox())!;
    await page.setViewportSize({ width: 1100, height: Math.ceil(place.y) + 70 });
    const point = { x: place.x + 40, y: place.y + 5 };
    const touch = await context.newCDPSession(page);
    const send = (type: string, touchPoints: object[]) =>
      touch.send("Input.dispatchTouchEvent", { type, touchPoints } as never);
    await send("touchStart", [point]);
    await expect(row(page, "run")).toHaveClass(/lifted/);
    await send("touchEnd", []);
    const menu = page.getByRole("dialog", { name: "セッションの操作" });
    await expect(menu).toBeVisible();
    await page.waitForTimeout(500);
    await expect(menu).toBeVisible();
    expect((await app.control("state")).opened).toEqual([]);
    await expect(page.locator(".session-item")).toHaveCount(15);
  });
});

test.describe("タブレットの幅", () => {
  test.use({ viewport: { width: 800, height: 900 } });
  test("列数の選択肢と値が、その幅のものに変わる", async ({ page }) => {
    await button(page, "グリッド表示").click();
    const columns = page.getByLabel("1行に並べる数");
    await expect(columns).toHaveValue("3");
    await expect(columns.locator("option")).toHaveCount(3);
    await page.setViewportSize({ width: 1200, height: 900 });
    await expect(columns).toHaveValue("4");
    await expect(columns.locator("option")).toHaveCount(5);
  });
});

test.describe("狭い画面", () => {
  test.use({ viewport: { width: 390, height: 800 } });
  test("横にはみ出さない", async ({ page }) => {
    await row(page, "run").waitFor();
    for (const name of ["セッション", "ストレージ", "エージェントメモリ", "会話履歴", "設定"]) {
      await button(page, name).click();
      await page.waitForTimeout(300);
      const width = await page.evaluate(() => document.documentElement.scrollWidth);
      expect(width, name).toBe(390);
      // 画面の名前も省略されない。
      const cut = (tabs: Element[]) => tabs.filter((tab) => tab.scrollWidth > tab.clientWidth);
      expect(await page.locator(".tabs .tab").evaluateAll(cut), name).toEqual([]);
    }
  });
});
