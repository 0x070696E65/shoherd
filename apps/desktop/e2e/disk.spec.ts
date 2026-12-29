import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { button, expect, hold, openMenu, row, test } from "./app";

const entry = (name: string) => `.disk-row:has(code:text("${name}"))`;

test("ストレージは、エージェントが作ったフォルダを先に、ツールのデータをその下に出す", async ({
  page,
}) => {
  await button(page, "ストレージ").click();
  const created = page.getByRole("region", { name: "エージェントが作ったフォルダ" });
  const managed = page.getByRole("region", { name: "ツールが使っているデータ" });
  await expect(created.getByRole("heading")).toContainText("6 件");
  await expect(created.locator(".disk-row")).toHaveCount(5);
  await button(page, "ほか 1 件を表示").click();
  await expect(created.locator(".disk-row")).toHaveCount(6);

  // 大きい順に並び、どの作業で作ったかが分かる。
  const largest = created.locator(".disk-row").first();
  await expect(largest).toContainText("~/photo-app/node_modules");
  await expect(largest).toContainText("Claude Code 調査結果をまとめて 最終更新");
  // どれも移せる。
  await expect(created.locator(".cleanup")).toHaveCount(6);
  await expect(created.locator(".disk-lock")).toHaveCount(0);

  // 見出しを押すと開閉し、画面を切り替えても残る。
  const heading = created.getByRole("button", { name: /^エージェントが作ったフォルダ/ });
  await heading.click();
  await expect(created.locator(".disk-row")).toHaveCount(0);
  await expect(created.getByRole("heading")).toContainText("6 件");
  await expect(managed.locator(".disk-row").first()).toBeVisible();
  await button(page, "会話履歴").click();
  await button(page, "ストレージ").click();
  await expect(managed.locator(".disk-row").first()).toBeVisible();
  await expect(created.locator(".disk-row")).toHaveCount(0);
  await heading.click();
  await expect(created.locator(".disk-row")).toHaveCount(5);

  // いちばん大きいものが先頭に来て、何のデータかと減らし方が分かる。
  const machine = managed.locator(".disk-row").first();
  await expect(machine).toContainText("Claude Desktop 仮想マシン");
  await button(machine, "これは何？").click();
  await expect(machine).toContainText("/storage");
  await expect(machine).toContainText("vm_bundles");
  await machine.locator(".disk-lock").click();
  await expect(page.locator(".toast")).toContainText("ツールが自分で管理しているデータ");

  // ツールを選ぶと、そのツールのものだけになる。
  await page
    .locator(".disk-categories")
    .getByRole("button", { name: /^Codex/ })
    .click();
  await expect(created).toContainText("エージェントが作ったフォルダはありません。");
  await expect(managed.locator(".disk-row")).toHaveCount(1);
  await expect(managed).toContainText("Codex データベース");
});

for (const name of ["会話履歴", "エージェントメモリ", "ストレージ"]) {
  test(`${name}の見出しは、一覧をスクロールしても動かない`, async ({ page }) => {
    await page.setViewportSize({ width: 1100, height: 360 });
    await button(page, name).click();
    await expect(button(page, "再計測")).toBeEnabled();
    const head = page.locator(".disk-head");
    const list = page.locator(".disk-list");
    // 内訳を開き、どの画面でも一覧がはみ出すようにする。
    if (name === "エージェントメモリ") {
      for (const toggle of await page.locator(".disk-toggle").all()) await toggle.click();
    }
    const before = (await head.boundingBox())!;
    expect(before.height).toBeLessThan(name === "ストレージ" ? 155 : 110);
    await list.hover();
    await page.mouse.wheel(0, 2000);
    await expect
      .poll(() =>
        list.evaluate((item) => item.scrollTop >= item.scrollHeight - item.clientHeight - 1),
      )
      .toBe(true);
    expect(await list.evaluate((item) => item.scrollTop)).toBeGreaterThan(0);
    expect(await head.boundingBox()).toEqual(before);
  });
}

test("画面を開いている間は5分ごとに調べ直し、その間も一覧を消さない", async ({ page }) => {
  await page.clock.install();
  await button(page, "会話履歴").click();
  await expect(button(page, "再計測")).toBeEnabled();
  const rows = await page.locator(".disk-row").count();
  expect(rows).toBeGreaterThan(0);

  // 計測の返事を止めておき、その間の一覧を見る。
  let measured = 0;
  let answer = () => {};
  const held = new Promise<void>((resolve) => (answer = resolve));
  await page.route("**/call", async (route) => {
    if (route.request().postDataJSON().type === "measure") {
      measured++;
      await held;
    }
    await route.continue();
  });
  await page.clock.runFor("04:30");
  expect(measured).toBe(0);
  await page.clock.runFor("00:45");
  await expect(page.getByRole("button", { name: "計測中…" })).toBeDisabled();
  expect(measured).toBe(1);
  await expect(page.locator(".renewing, .skeleton")).toHaveCount(0);
  await expect(page.locator(".disk-row")).toHaveCount(rows);
  answer();
  await page.clock.resume();
  await expect(button(page, "再計測")).toBeEnabled();
  await expect(page.locator(".disk-row")).toHaveCount(rows);
});

test("計測中は、調べ終えた件数と全部の件数を出す", async ({ page }) => {
  const answer = await hold(page, "measure");
  let scanning = { done: 0, total: 1 };
  await page.route("**/call", async (route) => {
    if (route.request().postDataJSON().type !== "disk-report") return route.fallback();
    const response = await route.fetch();
    const { ok } = await response.json();
    await route.fulfill({ response, json: { ok: { ...ok, scanning } } });
  });
  await button(page, "ストレージ").click();
  const progress = page.locator(".disk-progress");
  // 始めた直後は、全部の件数がまだ分からない。
  await expect(progress).toHaveText("計測中…");
  scanning = { done: 1313, total: 3358 };
  await expect(progress).toHaveText("計測中… 1,313 / 3,358 件");
  answer();
  // 問い合わせの途中でサーバーを止めない。
  await page.unrouteAll({ behavior: "wait" });
});

for (const name of ["会話履歴", "エージェントメモリ", "ストレージ"]) {
  test(`${name}を初めて計測している間は、行の形を仮に出す`, async ({ page }) => {
    const answer = await hold(page, "measure");
    await button(page, name).click();
    const panel = page.getByRole("region", { name, exact: true });
    await expect(panel).toHaveAttribute("aria-busy", "true");
    await expect(page.locator(".skeleton-row").first()).toBeVisible();
    await expect(page.locator(".disk-row, .disk-total")).toHaveCount(0);
    const drawn = (await page.locator(".skeleton-row").first().boundingBox())!;

    answer();
    await expect(page.locator(".disk-row").first()).toBeVisible();
    await expect(page.locator(".skeleton")).toHaveCount(0);
    await expect(panel).toHaveAttribute("aria-busy", "false");
    // 結果に替わっても、一覧の位置と行の高さは変わらない。
    if (name === "会話履歴") {
      const shown = (await page.locator(".disk-row").first().boundingBox())!;
      expect(Math.abs(shown.y - drawn.y)).toBeLessThanOrEqual(2);
      expect(Math.abs(shown.height - drawn.height)).toBeLessThanOrEqual(2);
    }
  });
}

test("再計測を押すと、一覧を残したまま、測り直す数字だけを仮の形にする", async ({ page }) => {
  await button(page, "会話履歴").click();
  await expect(button(page, "再計測")).toBeEnabled();
  const rows = await page.locator(".disk-row").count();
  const size = page.locator(".disk-row .disk-size > b").first();
  const color = () => size.evaluate((item) => getComputedStyle(item).color);
  const shown = await color();

  const answer = await hold(page, "measure");
  await button(page, "再計測").click();
  await expect.poll(color).not.toBe(shown);
  await expect(page.locator(".disk-row")).toHaveCount(rows);
  await expect(page.locator(".skeleton")).toHaveCount(0);
  answer();
  await expect(button(page, "再計測")).toBeEnabled();
  await expect.poll(color).toBe(shown);
});

test("パスを押すと Finder、アイコンからターミナルで開ける", async ({ page, app }) => {
  await button(page, "ストレージ").click();
  await page.locator(entry("~/photo-app/dist")).locator(".disk-path").click();
  await page.getByLabel("~/photo-app/dist の開き方を選択").click();
  await button(page, "ターミナルで開く").click();
  await expect.poll(async () => (await app.control("state")).opened.length).toBe(2);
});

for (const [name, tool, storage] of [
  ["会話履歴", "Codex", /^Folder\(".*\/codex\/sessions"\)$/],
  ["エージェントメモリ", "Claude Code", /^Folder\(".*\/claude\/projects\/.*\/memory"\)$/],
] as const) {
  test(`${name}のパスを押すと、そのディレクトリが開く。保存先はメニューから開く`, async ({
    page,
    app,
  }) => {
    await button(page, name).click();
    await page.getByLabel("エージェント", { exact: true }).selectOption(tool);
    const opened = async () => (await app.control("state")).opened;
    const line = page.locator(".disk-row").first();
    await line.locator(".disk-path").click();
    await expect.poll(opened).toEqual([expect.stringMatching(/^Folder\(".*\/work\/[^/]+"\)$/)]);
    await line.locator(".disk-icon").first().click();
    await button(page, "保存先を開く").click();
    await expect.poll(async () => (await opened()).at(-1)).toMatch(storage);
  });
}

test("行を押すと内訳を開閉し、内訳のファイルを押すと Finder で示す", async ({ page, app }) => {
  await button(page, "会話履歴").click();
  await page.getByLabel("エージェント", { exact: true }).selectOption("Codex");
  const opened = async () => (await app.control("state")).opened;
  const line = page.locator(".disk-row").first();
  const details = line.locator(".disk-details");
  // パスの右の空いた所、補足、容量のどこを押しても同じ。
  const path = (await line.locator(".disk-path").boundingBox())!;
  await page.mouse.click(path.x + path.width + 60, path.y + path.height / 2);
  await expect(details).toBeVisible();
  await line.locator(".disk-body > small").click();
  await expect(details).toHaveCount(0);
  await line.locator(".disk-size > b").click();
  await expect(details).toBeVisible();
  expect(await opened()).toEqual([]);

  await details.locator(".disk-path").first().click();
  const file = /^Reveal\(".*\/codex\/sessions\/.*\/rollout-[^/]+\.jsonl"\)$/;
  await expect.poll(opened).toEqual([expect.stringMatching(file)]);
  // 名前の右のアイコンは、同じファイルをエディタで開く。
  await details
    .getByRole("button", { name: /\.jsonl をエディタで開く$/ })
    .first()
    .click();
  await expect
    .poll(async () => (await opened()).at(-1))
    .toMatch(/^Text\(".*\/rollout-[^/]+\.jsonl"\)$/);
  // 内訳の中の、ほかの場所を押しても閉じない。
  await details.locator("time").first().click();
  await expect(details).toBeVisible();
});

test("作ったフォルダの行を押すと、中のファイルをツリーで見せる", async ({ page, app }) => {
  await button(page, "ストレージ").click();
  const opened = async () => (await app.control("state")).opened;
  const line = page.locator(entry("~/photo-app/dist"));
  await line.locator(".disk-body > small").click();
  const items = line.locator(".disk-tree li");
  const names = line.locator(".disk-tree .disk-path");
  // 大きい順に並び、フォルダは中の合計を出す。
  await expect(names).toHaveText(["0", "1", "2", "assets/", "index.html"]);
  await expect(items.nth(3)).toContainText(/5\d(\.\d)? KB/);

  // フォルダは、名前のほかを押すと、中をその下に出す。
  await items.nth(3).locator(".disk-bytes").click();
  await expect(names).toHaveText(["0", "1", "2", "assets/", "fonts/", "index.html"]);
  await button(line, "assets/fonts/").first().click();
  await expect(names).toHaveText(["0", "1", "2", "assets/", "fonts/", "a.woff2", "index.html"]);
  const left = (index: number) => names.nth(index).evaluate((x) => x.getBoundingClientRect().left);
  expect(await left(5)).toBeGreaterThan(await left(4));
  expect(await left(6)).toBe(await left(3));
  expect(await opened()).toEqual([]);

  // 名前を押すと Finder で示す。テキストのファイルだけは、エディタでも開ける。
  await names.nth(5).click();
  await expect.poll(opened).toEqual([expect.stringMatching(/^Reveal\(".*\/fonts\/a\.woff2"\)$/)]);
  await names.nth(4).click();
  await expect.poll(async () => (await opened()).at(-1)).toMatch(/^Folder\(".*\/fonts\/?"\)$/);
  await expect(line.getByLabel("a.woff2 をエディタで開く")).toHaveCount(0);
  await line.getByLabel("index.html をエディタで開く").click();
  await expect.poll(async () => (await opened()).at(-1)).toMatch(/^Text\(".*\/index\.html"\)$/);
  // 中のものだけを移すことはできない。
  await expect(line.locator(".disk-details .cleanup")).toHaveCount(0);

  // 閉じたフォルダは、中に開いたものもまとめて隠す。
  await items.nth(3).locator(".disk-bytes").click();
  await expect(names).toHaveText(["0", "1", "2", "assets/", "index.html"]);
  await line.locator(".disk-size > b").click();
  await expect(line.locator(".disk-details")).toHaveCount(0);
});

// ゴミ箱へ移す操作は、偽の実行部品でも確定しない。
test("ゴミ箱に移す前に、対象を確かめられる", async ({ page, app }) => {
  await button(page, "ストレージ").click();
  await page.getByLabel("~/photo-app/dist をゴミ箱に移す").click();
  const dialog = page.getByRole("dialog", { name: "削除しますか？" });
  await expect(dialog).toContainText("~/photo-app/dist");
  await expect(dialog).toContainText("やり直すと、もう一度作られます");
  await expect(button(page, "削除")).toBeEnabled();
  await expect(button(page, "キャンセル")).toBeFocused();
  await button(page, "キャンセル").click();
  await expect(dialog).toHaveCount(0);
  await page.getByLabel("~/photo-app/results をゴミ箱に移す").click();
  await expect(dialog).toContainText("作り直せないものが入っているかもしれません");
  await expect(button(page, "削除")).toBeEnabled();
  await button(page, "キャンセル").click();
  // 進行中のセッションがある作業ツリーは移さない。
  await button(page, "ほか 1 件を表示").click();
  await page.getByLabel(/fix-login をゴミ箱に移す$/).click();
  await expect(dialog).toContainText("使用中の可能性があるため、削除できません");
  await expect(button(page, "削除")).toBeDisabled();
  await button(page, "キャンセル").click();

  await button(page, "会話履歴").click();
  await page.getByLabel("~/web-ui をゴミ箱に移す").click();
  await expect(dialog).toContainText("使用中の可能性があるため、会話 1 件は削除できません");
  await page.keyboard.press("Escape");

  await button(page, "エージェントメモリ").click();
  await page.getByLabel("~/web-ui をゴミ箱に移す").click();
  await expect(dialog).toContainText("メモリフォルダ全体をゴミ箱に移します");
  await page.keyboard.press("Escape");
  expect((await app.control("state")).trashed).toEqual([]);
});

test("エージェントメモリと会話履歴は、内訳を開ける", async ({ page }) => {
  await button(page, "エージェントメモリ").click();
  const memory = page.locator(entry("~/web-ui"));
  await button(memory, "メモリファイル").click();
  await expect(memory).toContainText("style.md");
  await expect(page.locator(".disk-row")).toHaveCount(3);
  // 全体で共通のものは、ツールごとに1行にする。
  await page.getByLabel("エージェント", { exact: true }).selectOption("Grok");
  const shared = page.locator(".disk-row");
  await expect(shared).toContainText("すべてのディレクトリ（共通）Grok 1 ファイル");
  await button(shared, "メモリファイル").click();
  await expect(shared).toContainText("Grok のすべてのディレクトリで共有されます");
  await expect(shared.locator("li")).toContainText(["topics/reply.md"]);
  await button(page, "会話履歴").click();
  const history = page.locator(entry("~/api-server")).filter({ hasText: "Claude Code" });
  await expect(history).toContainText("会話 4 件");
});

test("会話履歴は、agy と Grok の会話も出し、まだ会話がないツールも選べる", async ({ page }) => {
  await button(page, "会話履歴").click();
  const agent = page.getByLabel("エージェント");
  const tools = ["Claude Code", "Codex", "Antigravity (agy)", "Grok", "OpenCode"];
  await expect(agent.locator("option")).toHaveText(["すべてのエージェント", ...tools]);
  await agent.selectOption("Antigravity (agy)");
  await expect(page.locator(".disk-row")).toHaveCount(1);
  const agy = page.locator(entry("~/search-api"));
  await expect(agy).toContainText("Antigravity (agy) 会話 2 件");
  await button(agy, "会話ファイル").click();
  await expect(agy.locator("li")).toContainText([
    /conversations\/\S+\.db/,
    /conversations\/\S+\.db/,
  ]);
  // データベースなので、エディタでは開かない。
  await expect(agy.locator(".disk-edit")).toHaveCount(0);
  await expect(agy).toContainText("gemini/antigravity-cli/");
  await page.getByLabel("~/search-api をゴミ箱に移す").click();
  const dialog = page.getByRole("dialog", { name: "削除しますか？" });
  await expect(dialog).toContainText("使用中の可能性があるため、会話 1 件は削除できません");
  await expect(dialog).toContainText("Antigravity (agy) の一覧には残ることがあります");
  await page.keyboard.press("Escape");
  await agent.selectOption("Grok");
  await expect(page.locator(".disk-row")).toHaveCount(1);
  await expect(page.locator(".disk-row")).toContainText("Grok 会話 1 件");
});

test("OpenCode の会話は、題名で見せる。元に戻せないので、1件ずつ確かめて消す", async ({
  page,
  app,
}) => {
  await button(page, "会話履歴").click();
  await page.getByLabel("エージェント", { exact: true }).selectOption("OpenCode");
  const line = page.locator(".disk-row");
  await expect(line).toContainText("~/web-ui");
  await expect(line).toContainText("OpenCode 会話 1 件");
  await button(line, "会話ファイル").click();
  await expect(line.locator("li")).toContainText("変更をレビューして");
  await expect(line.locator("> .cleanup")).toHaveCount(0);
  await line.locator(".disk-lock").click();
  await expect(page.getByRole("status").last()).toContainText("1件ずつ削除してください");
  await button(line, "変更をレビューして を完全に削除").click();
  const dialog = page.getByRole("dialog", { name: "削除しますか？" });
  await expect(dialog.locator("dd").first()).toHaveText("変更をレビューして");
  await expect(dialog).toContainText("ゴミ箱には入らず、元に戻せません");
  await expect(button(dialog, "削除")).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(line).toContainText("OpenCode 会話 1 件");
  // 保存先を開くと、データベースのファイルを示す。
  await line.locator(".disk-folder").click();
  await button(page, "保存先を開く").click();
  const opened = async () => (await app.control("state")).opened;
  await expect.poll(opened).toEqual([expect.stringMatching(/^Reveal\(".*\/opencode\.db"\)$/)]);
});

test("内訳の矢印は、押せる範囲の色が変わる。開いても、行の中のものは動かない", async ({ page }) => {
  await button(page, "会話履歴").click();
  const line = page.locator(".disk-row").first();
  const toggle = line.locator(".disk-toggle");
  const color = () => toggle.evaluate((item) => getComputedStyle(item).backgroundColor);
  await line.locator(".disk-path").hover();
  const plain = await color();
  await toggle.hover();
  expect(await color()).not.toBe(plain);

  const places = async () => [
    await line.locator(".disk-folder").boundingBox(),
    await line.locator("> .cleanup").boundingBox(),
    await toggle.boundingBox(),
  ];
  const closed = await places();
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(line.locator(".disk-details li").first()).toBeVisible();
  expect(await places()).toEqual(closed);
  // 内訳の右端は行の容量に揃え、その外にスクロールバーの場所を空ける。
  const right = (selector: string) =>
    line
      .locator(selector)
      .first()
      .evaluate((item) => item.getBoundingClientRect().right);
  const edge = await right(".disk-size > b");
  expect(Math.abs((await right(".disk-details li")) - edge)).toBeLessThanOrEqual(1);
  expect((await right(".disk-details ul")) - edge).toBeGreaterThanOrEqual(16);
  await toggle.click();
  await expect(line.locator(".disk-details")).toHaveCount(0);
});

test("会話履歴は、内訳から1件だけを選んで、移す前に確かめられる", async ({ page, app }) => {
  await button(page, "会話履歴").click();
  await page.getByLabel("エージェント", { exact: true }).selectOption("Antigravity (agy)");
  const line = page.locator(entry("~/search-api"));
  await line.locator(".disk-toggle").click();
  await expect(line.locator(".disk-details li")).toHaveCount(2);
  // 1件は使用中で、もう1件は前に終わっている。
  const one = line.locator(".disk-details li").filter({ hasText: "00a8.db" });
  await expect(one.locator("time")).toHaveText(/\d+:\d\d/);
  await one.getByRole("button", { name: /00a8\.db をゴミ箱に移す$/ }).click();
  const dialog = page.getByRole("dialog", { name: "削除しますか？" });
  await expect(dialog.locator("dd").first()).toHaveText(/00a8\.db$/);
  await expect(dialog).toContainText("ゴミ箱に移します。この会話は再開できなくなります");
  await expect(dialog).not.toContainText("使用中");
  await button(page, "キャンセル").click();
  // 開いたままなので、続けて別の会話を選べる。
  await expect(one).toBeVisible();
  expect((await app.control("state")).trashed).toEqual([]);

  await button(page, "エージェントメモリ").click();
  await page.locator(".disk-toggle").first().click();
  await expect(page.locator(".disk-details li").first()).toBeVisible();
  await expect(page.locator(".disk-details .cleanup")).toHaveCount(0);
});

/** ツールのファイルの中身と更新時刻。 */
function fingerprint(root: string) {
  const files = ["claude", "codex", "t3", "gemini", "grok"].flatMap((name) =>
    readdirSync(join(root, name), { recursive: true, withFileTypes: true })
      .filter((item) => item.isFile())
      .map((item) => join(item.parentPath, item.name)),
  );
  return files.sort().map((path) => {
    const hash = createHash("sha256").update(readFileSync(path)).digest("hex");
    return [path, hash, statSync(path).mtimeMs];
  });
}

test("画面を見ても操作しても、ツールのファイルは変わらない", async ({ page, app }) => {
  const { root } = await app.control("state");
  const before = fingerprint(root);
  expect(before.length).toBeGreaterThan(10);
  for (const name of ["ストレージ", "エージェントメモリ", "会話履歴", "設定", "セッション"]) {
    await button(page, name).click();
    if (["ストレージ", "エージェントメモリ", "会話履歴"].includes(name)) {
      await button(page, "再計測").click();
      await expect(button(page, "再計測")).toBeEnabled();
    }
  }
  await openMenu(page, "stop");
  await button(page, "緑").click();
  await expect(row(page, "stop")).toHaveClass(/marked/);
  await page.keyboard.press("Escape");
  await openMenu(page, "broken");
  await button(page, "削除").click();
  await button(page, "キャンセル").click();
  await openMenu(page, "stop");
  await button(page, "監視対象から外す").click();
  await row(page, "t3").locator(".ws-tag").click();
  await row(page, "done").locator(".session-chevron").click();
  await button(page, "コンテキストを開く").click();
  await openMenu(page, "run");
  await button(page, "プロセスを終了する").click();
  await button(page, "終了する").click();
  await expect(row(page, "run").locator(".state")).toContainText("停止");
  expect(fingerprint(root)).toEqual(before);
});

test.describe("読み取り専用", () => {
  test.use({ args: ["--read-only"] });
  test("ゴミ箱と終了を選べない", async ({ page }) => {
    await page.locator('[data-id="claude-code:run"]').hover();
    await page.locator('[data-id="claude-code:run"] .session-more').click();
    await expect(button(page, "プロセスを終了する")).toHaveCount(0);
    await expect(button(page, "削除")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await button(page, "会話履歴").click();
    // 押せない理由を、押したときに伝える。
    await page.getByLabel("~/web-ui をゴミ箱に移す").click({ force: true });
    await expect(page.locator(".toast")).toContainText("読み取り専用");
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });
});
