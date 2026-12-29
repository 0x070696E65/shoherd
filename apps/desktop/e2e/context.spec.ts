import { readFileSync } from "node:fs";
import type { Locator, Page, Request } from "@playwright/test";
import { button, expect, hold, row, saveSettings, test } from "./app";

const panel = (page: Page) => page.locator(".session-detail");
const part = (page: Page, name: string) =>
  panel(page).getByRole("button", { name: new RegExp(`^${name}`) });
const expand = (page: Page, id: string) => row(page, id).locator(".metrics").click();

test("行を押すと、送られている内容が項目ごとに開き、もう一度押すと閉じる", async ({
  page,
  app,
}) => {
  await expand(page, "run");
  await expect(panel(page).locator(".context-name")).toHaveText([
    "ツールの定義2 件",
    "システムプロンプトエージェントの役割や動き方を決める、最初の指示",
    "指示ファイルCLAUDE.md や AGENTS.md に書かれた決まり",
    "要約長くなった会話の代わりに送る、これまでのまとめ",
    "スキルと追加の指示",
    "メッセージ5 件 発言やツールの実行結果を、起きた順に混ぜて送る",
    "過去の要約以前のまとめ。今はもう送られていない",
  ]);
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
  await expect(panel(page)).toContainText("合計 42k tokens 項目ごとの量は目安");
  // もう送られていないものには、量を出さない。
  await expect(panel(page).locator(".context-size").last()).toHaveText("");

  await part(page, "指示ファイル").click();
  await expect(panel(page)).toContainText("~/web-ui/CLAUDE.md");
  await expect(panel(page)).toContainText("変更したら確認する");

  // 発言、実行結果、足された文は、メッセージの中にある。
  await part(page, "メッセージ").click();
  await expect(panel(page).locator(".context-group .context-name")).toHaveText([
    "発言あなたの指示と、エージェントの返事",
    "ツールの実行結果2 件",
    "途中で足された文2 件",
  ]);
  const inner = panel(page).locator(".context-group .context-size");
  expect(await right(inner.first())).toBeCloseTo(
    await right(panel(page).locator(".context-size").first()),
    0,
  );

  // いくつもあるものは、見出しだけを並べる。
  await part(page, "途中で足された文").click();
  await expect(panel(page)).not.toContainText("残りの作業を確かめる");
  await part(page, "todo_reminder").click();
  await expect(panel(page)).toContainText("残りの作業を確かめる");
  await part(page, "ツールの実行結果").click();
  await expect(panel(page).getByText("pnpm test --token ***")).toBeVisible();
  await part(page, "Read: ").click();
  await expect(panel(page)).toContainText("長いので途中まで");

  await part(page, "発言").click();
  await part(page, "あなた 一覧の並べ替えを直して").click();
  await expect(panel(page).locator("pre", { hasText: /^一覧の並べ替えを直して$/ })).toBeVisible();

  // 過去の要約は、圧縮した時刻だけを並べる。
  await part(page, "過去の要約").click();
  const past = panel(page).locator(".context-entry", { hasNot: page.locator("span") });
  // 前の日のものには、日付が付く。
  await expect(past).toHaveText([/^(\d+\/\d+ \d{2}:\d{2}|\d{2}:\d{2}:\d{2})$/]);
  await past.click();
  await expect(panel(page)).toContainText("一覧の表示を作り始めた。");

  // ほかの行を開いても、閉じない。
  await expand(page, "wait");
  await expect(panel(page)).toHaveCount(2);
  await expect(panel(page).getByText("一覧の表示を作り始めた。")).toBeAttached();
  await expand(page, "wait");
  await expand(page, "run");
  await expect(panel(page)).toHaveCount(0);
  expect((await app.control("state")).opened).toEqual([]);
});

test("開いても閉じても、押した見出しの位置は動かない", async ({ page }) => {
  const list = page.locator(".session-list");
  const top = async (area: Locator) => (await area.boundingBox())!.y;
  // 中身が画面の下にはみ出す場所で確かめる。
  const title = row(page, "run").locator(".session-title");
  await title.scrollIntoViewIfNeeded();
  const before = await top(title);
  await row(page, "run").locator(".session-chevron").click();
  await expect(button(page, "セッションを開く")).toBeAttached();
  expect(await top(title)).toBe(before);

  const head = part(page, "過去の要約");
  await head.scrollIntoViewIfNeeded();
  const [at, scrolled] = [await top(head), await list.evaluate((area) => area.scrollTop)];
  await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "true");
  expect(await top(head)).toBe(at);
  await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "false");
  expect(await top(head)).toBe(at);
  expect(await list.evaluate((area) => area.scrollTop)).toBe(scrolled);
});

test("長い一覧は決まった高さの中でスクロールし、見出しが上に残る", async ({ page, app }) => {
  for (let index = 0; index < 20; index++) await app.control("complete", { session: "run" });
  await expand(page, "run");
  await part(page, "メッセージ").click();
  await part(page, "発言").click();
  const list = panel(page).locator(".context-entries");
  const entries = list.locator(".context-entry");
  await expect(entries.nth(20)).toBeAttached();
  const height = async () => (await list.boundingBox())!.height;
  expect(await height()).toBeLessThan(400);
  const outer = page.locator(".session-list");
  await list.scrollIntoViewIfNeeded();
  const place = await outer.evaluate((area) => area.scrollTop);
  await list.evaluate((area) => area.scrollTo(0, area.scrollHeight));
  await expect(entries.last()).toBeInViewport();
  expect(await outer.evaluate((area) => area.scrollTop)).toBe(place);

  // 長い文の途中でも、その見出しで閉じられる。
  await part(page, "発言").click();
  await part(page, "ツールの実行結果").click();
  const long = part(page, "Read: ");
  await long.click();
  expect(await height()).toBeLessThan(400);
  await list.evaluate((area) => area.scrollTo(0, 2000));
  const gap = async () => (await long.boundingBox())!.y - (await list.boundingBox())!.y;
  await expect.poll(gap).toBeCloseTo(0, 0);
  await long.click();
  await expect(long).toHaveAttribute("aria-expanded", "false");
  await expect(long).toBeInViewport();
  expect(await gap()).toBeGreaterThanOrEqual(0);
});

test("開き直すと、読み直す間も前の内容を見せる", async ({ page }) => {
  await expand(page, "run");
  await expect(part(page, "要約")).toBeVisible();
  await expand(page, "run");
  await expect(panel(page)).toHaveCount(0);

  const answer = await hold(page, "context");
  await expand(page, "run");
  await expect(part(page, "要約")).toBeVisible();
  await expect(panel(page).locator(".context-parts.skeleton")).toHaveCount(0);
  await expect(button(page, "更新")).toHaveAttribute("aria-busy", "true");
  answer();
  await expect(button(page, "更新")).toHaveAttribute("aria-busy", "false");
});

test("読み込み中は、項目の形だけを仮に出す", async ({ page }) => {
  const answer = await hold(page, "context");
  await expand(page, "run");
  await expect(panel(page).getByRole("status")).toHaveClass(/skeleton/);
  // タブの切り替えだけを出す。
  await expect(panel(page).getByRole("button")).toHaveText([
    "コンテキスト",
    "ネットワーク",
    "ストレージ",
  ]);
  const height = async () =>
    (await panel(page).locator(".context-head").first().boundingBox())!.height;
  const drawn = await height();

  answer();
  await expect(button(page, "セッションを開く")).toBeVisible();
  await expect(panel(page).locator(".context-parts.skeleton")).toHaveCount(0);
  expect(Math.abs((await height()) - drawn)).toBeLessThanOrEqual(1);
});

test("コンテキストはエディタで、セッションは元のツールで開く", async ({ page, app }) => {
  const opened = async () => (await app.control("state")).opened;
  await expand(page, "run");
  await button(page, "コンテキストを開く").click();
  await expect.poll(opened).toEqual([expect.stringMatching(/^Text\(".*web-ui-run\.md"\)$/)]);
  const [file] = (await opened())[0].match(/\/.*\.md/)!;
  expect(readFileSync(file, "utf8")).toContain("一覧の表示を作り始めた。");

  await expand(page, "run");
  await expand(page, "t3");
  await button(page, "セッションを開く").click();
  await expect.poll(async () => (await opened()).at(-1)).toBe('Url("t3code://threads/env-1/t")');
});

test("会話が進むと、開いたまま読み直す。更新のアイコンと未確認の点は変わらない", async ({
  page,
  app,
}) => {
  await expand(page, "run");
  await part(page, "メッセージ").click();
  await part(page, "発言").click();
  await part(page, "あなた 一覧の並べ替えを直して").click();
  const refresh = button(page, "更新");
  await expect(refresh).toHaveAttribute("aria-busy", "false");
  const spun = await refresh.evaluateHandle((icon) => {
    const seen = { count: 0 };
    new MutationObserver(() => seen.count++).observe(icon, { attributes: true, childList: true });
    return seen;
  });

  await app.control("complete", { session: "run" });
  await expect(part(page, "エージェント 直しました。")).toBeVisible();
  expect(await spun.evaluate((seen) => seen.count)).toBe(0);
  await expect(part(page, "あなた 一覧の並べ替えを直して")).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  await expect(row(page, "run").locator(".unread")).toBeVisible();

  await refresh.click();
  await expect(refresh).toHaveAttribute("aria-busy", "true");
  await expect(refresh).toHaveAttribute("aria-busy", "false");
});

test("ログが変わらない間と、監視を止めている間は、読み直さない", async ({ page, app }) => {
  let asked = 0;
  const answers: unknown[] = [];
  const isAsked = (request: Request) => request.postDataJSON()?.type === "context";
  page.on("request", (request) => void (asked += Number(isAsked(request))));
  page.on("response", async (response) => {
    if (isAsked(response.request())) answers.push(await response.json());
  });
  await expand(page, "run");
  await expect.poll(() => answers.length, { timeout: 10_000 }).toBe(3);
  expect(answers.slice(1)).toEqual([{ ok: null }, { ok: null }]);

  await button(page, "設定").click();
  await saveSettings(page, () => page.getByLabel("監視を有効にする").click());
  await button(page, "セッション").click();
  await expand(page, "run");
  await expect(button(page, "更新")).toHaveAttribute("aria-busy", "false");
  const before = asked;
  await app.control("complete", { session: "run" });
  await page.waitForTimeout(3000);
  expect(asked).toBe(before);
  // 自分で押したときは読む。
  await button(page, "更新").click();
  await expect(part(page, "メッセージ")).toContainText("6 件");
});

test("読めないものは、そのことを示す", async ({ page }) => {
  const codex = "00000000-0000-0000-0000-000000000001";
  await expand(page, codex);
  await part(page, "要約").click();
  await expect(panel(page)).toContainText("暗号化されていて読めません");
  await expect(panel(page)).toContainText("ツールの定義記録にありません");
  await expect(panel(page)).toContainText("合計 83k / 272k tokens");
});

test("agy と Grok の内容も、送る順に並ぶ", async ({ page }) => {
  const names = () =>
    panel(page)
      .locator(".context-name")
      .evaluateAll((all) => all.map((one) => one.firstChild!.textContent));
  const agy = "00000000-0000-0000-0000-0000000000a9";
  await expand(page, agy);
  await expect(panel(page)).toContainText("ツールの定義");
  expect(await names()).toEqual([
    "ツールの定義",
    "システムプロンプト",
    "指示ファイル",
    "スキルと追加の指示",
    "メッセージ",
  ]);
  await part(page, "指示ファイル").click();
  await expect(panel(page)).toContainText("速さを測ってから直す");

  await expand(page, agy);
  await expand(page, "grok");
  // Grok は、ツールの定義を記録に残さない。
  await expect(panel(page)).toContainText("ツールの定義記録にありません");
  expect(await names()).toEqual([
    "ツールの定義",
    "システムプロンプト",
    "指示ファイル",
    "スキルと追加の指示",
    "メッセージ",
  ]);
  await expect(button(page, "コンテキストを開く")).toBeVisible();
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
  expect(opened.y).toBeCloseTo(card.y + card.height + 4, 0);
  expect(opened.width).toBeGreaterThan(grid.width - 60);
  // 開いた段にも、すき間なくカードが並ぶ。
  const tops = await page
    .locator(".session-item")
    .evaluateAll((items) => items.map((item) => item.getBoundingClientRect().top));
  expect(tops.filter((top) => Math.abs(top - card.y) < 1)).toHaveLength(4);

  // 同じ段のもう1枚を開くと、下に並ぶ。どのカードのものかは、作業名で分かる。
  const next = await page
    .locator(".session-item:not(.expanded)")
    .evaluateAll(
      (items, top) =>
        items.find((item) => Math.abs(item.getBoundingClientRect().top - top) < 1)!.dataset.id!,
      card.y,
    );
  await page.locator(`[data-id="${next}"] .session-chevron`).click();
  await expect(panel(page)).toHaveCount(2);
  await expect(panel(page).locator(".detail-title").first()).toBeVisible();

  await button(page, "選択").click();
  await expect(panel(page)).toHaveCount(0);
  await row(page, "run").click();
  await expect(page.getByText("1件を選択中")).toBeVisible();
});

test.describe("狭い画面", () => {
  test.use({ viewport: { width: 360, height: 760 } });
  test("コンテキストを開いても、横にはみ出さない", async ({ page }) => {
    await expand(page, "run");
    await part(page, "メッセージ").click();
    await part(page, "ツールの実行結果").click();
    await part(page, "Read: ").click();
    await expect(button(page, "コンテキストを開く")).toBeAttached();
    const list = page.locator(".session-list");
    expect(await list.evaluate((area) => area.scrollWidth - area.clientWidth)).toBe(0);
    const parts = page.locator(".context-parts");
    expect(await parts.evaluate((area) => area.scrollWidth - area.clientWidth)).toBe(0);
  });
});

for (const language of ["pt-BR", "es-ES", "en-US"]) {
  test.describe(language, () => {
    test.use({ args: ["--language", language] });
    test("量の表記が長くても、右端が揃い、棒に重ならない", async ({ page }) => {
      // 3桁の量まで確かめる。
      await page.route("**/call", async (route) => {
        const response = await route.fetch();
        const body = (await response.text()).replace(/"tokens":4\d{4}\b/g, '"tokens":188000');
        await route.fulfill({ response, body });
      });
      await expand(page, "run");
      const long = page.locator(".context-head", { hasText: "188k" });
      await expect(long).toHaveCount(1);
      const end = await row(page, "run").locator(".metrics").boundingBox();
      const bar = await long.locator(".context-bar").boundingBox();
      const text = await long.locator(".context-size").evaluate((size) => {
        const range = document.createRange();
        range.selectNodeContents(size);
        const { left, right } = range.getBoundingClientRect();
        return { left, right };
      });
      expect(text.right).toBeCloseTo(end!.x + end!.width, 0);
      expect(text.left - (bar!.x + bar!.width)).toBeGreaterThan(8);
    });
  });
}
