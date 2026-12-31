import { execFileSync } from "node:child_process";
import type { Locator, Page } from "@playwright/test";
import {
  button,
  expect,
  openMenu,
  openSettings,
  openTools,
  pickTool,
  row,
  saveSettings,
  tell,
  test,
} from "./app";

/** ツールの行。 */
const provider = (page: Page, name: string) => page.locator(".provider", { hasText: name });
const modelButton = (page: Page) => page.getByRole("button", { name: /^モデル: / });

async function openProvider(page: Page, name: string) {
  await openSettings(page, "監視");
  await provider(page, name).locator(".provider-head").click();
}

/** 羊、波、作ったアイコンの絵が、どれも動いているか、どれも止まっているか。 */
async function expectMotion(icons: Locator, isMoving: boolean) {
  const wave = icons.locator("svg.icon-picture path");
  await expect.poll(() => wave.evaluate((path) => path.getAnimations().length)).toBe(+isMoving);
  // 動く PNG には、コマの数を表す acTL がある。
  const isAnimated = (image: HTMLImageElement) =>
    atob(image.src.slice(image.src.indexOf(",") + 1)).includes("acTL");
  for (const image of await icons.locator("img").all()) {
    await expect.poll(() => image.evaluate(isAnimated)).toBe(isMoving);
  }
}

test("初回の案内は、閉じると起動し直しても出ない", async ({ page, app }) => {
  const welcome = page.getByRole("complementary", { name: "監視を始めました" });
  await expect(welcome).toContainText("Claude Code: 会話ログ 12 件");
  await saveSettings(page, () => button(page, "閉じる").click());
  await expect(welcome).toHaveCount(0);
  await app.control("restart");
  await page.reload();
  await row(page, "run").waitFor();
  await expect(welcome).toHaveCount(0);
});

test("メニューの「設定」で、どの画面からでも設定が開く", async ({ page }) => {
  await button(page, "会話履歴").click();
  await tell(page, "open-settings");
  await expect(page.getByLabel("監視を有効にする")).toBeVisible();
});

test("ウィンドウを作り直すと同じ画面に戻り、起動し直すとセッションから始まる", async ({
  page,
  app,
}) => {
  await button(page, "ストレージ").click();
  await page.reload();
  await expect(button(page, "ストレージ")).toHaveAttribute("aria-current", "page");
  await app.control("restart");
  await page.reload();
  await expect(button(page, "セッション")).toHaveAttribute("aria-current", "page");
  await row(page, "run").waitFor();
});

test("画面が動き始める前に選ばれた「設定」も、動き始めたら開く", async ({ page }) => {
  await button(page, "会話履歴").click();
  await page.addInitScript(() => Object.assign(window, { notices: [{ type: "open-settings" }] }));
  await page.reload();
  await expect(page.getByLabel("監視を有効にする")).toBeVisible();
  // 読んだものは残らない。
  await button(page, "会話履歴").click();
  await tell(page, "session-opened", { id: "claude-code:run", error: null });
  await expect(page.getByLabel("監視を有効にする")).toHaveCount(0);
});

test("設定は起動し直しても残る", async ({ page, app }) => {
  await button(page, "設定").click();
  await page.getByLabel("CPU の警告色").fill("1");
  await saveSettings(page, () => page.getByLabel("CPU の警告色").press("Enter"));
  await saveSettings(page, () => page.getByRole("switch", { name: "T3 Code" }).click());
  await expect(page.getByRole("switch", { name: "T3 Code" })).not.toBeChecked();
  await app.control("restart");
  await page.reload();
  await button(page, "設定").click();
  await expect(page.getByLabel("CPU の警告色")).toHaveValue("1");
  await expect(page.getByRole("switch", { name: "T3 Code" })).not.toBeChecked();
  await button(page, "セッション").click();
  await expect(row(page, "run").locator(".resource.high")).toHaveCount(1);
  // ChatGPT の値はアプリ全体のものなので、基準を超えても警告色にしない。
  const shared = page.locator(".session-item", { hasText: "検索の結果を絞り込む" });
  await expect(shared.locator(".resource")).toContainText("%");
  await expect(shared.locator(".resource.high")).toHaveCount(0);
  const tools = await openTools(page);
  await expect(tools.getByLabel("ChatGPT")).toBeVisible();
  await expect(tools.getByLabel("T3 Code")).toHaveCount(0);
});

test("GPU の基準を下げると、超えた行を警告色にする", async ({ page }) => {
  test.skip(process.platform !== "darwin", "GPU の使用率は macOS でだけ分かる");
  await expect(row(page, "run").locator(".metric.gpu")).toBeVisible();
  await expect(row(page, "run").locator(".resource.high")).toHaveCount(0);
  await button(page, "設定").click();
  await page.getByLabel("GPU の警告色").fill("30");
  await saveSettings(page, () => page.getByLabel("GPU の警告色").press("Enter"));
  await button(page, "セッション").click();
  await expect(row(page, "run").locator(".resource.high")).toHaveCount(1);
});

test("メニューバーのアイコンの動きは最初からオンで、止めると起動し直しても残る", async ({
  page,
  app,
}) => {
  test.skip(process.platform !== "darwin", "動くのは macOS だけ");
  await openSettings(page, "アイコン");
  const animation = page.getByLabel("メニューバーのアイコンを動かす");
  await expect(animation).toBeChecked();
  await saveSettings(page, () => animation.click());
  await app.control("restart");
  await page.reload();
  await openSettings(page, "アイコン");
  await expect(animation).not.toBeChecked();
});

test("監視を止めると、変化を取り込まない", async ({ page, app }) => {
  await button(page, "設定").click();
  await saveSettings(page, () => page.getByLabel("監視を有効にする").click());
  await button(page, "セッション").click();
  await expect(page.getByText("監視を一時停止中")).toBeVisible();
  const { notified } = await app.control("complete", { session: "run" });
  expect(notified.filter(([, body]) => body.includes("一覧の並べ替えを修正"))).toEqual([]);

  const duration = row(page, "run").locator(".duration");
  const before = await duration.textContent();
  await page.waitForTimeout(2500);
  await expect(duration).toHaveText(before!);
  await expect(row(page, "run")).toContainText("進行中");

  // 自分の操作はすぐに反映する。
  await openMenu(page, "stop");
  await button(page, "監視対象から外す").click();
  await expect(row(page, "stop")).toHaveCount(0);

  // 止めたまま起動し直しても、一覧は出る。
  await app.control("restart");
  await page.reload();
  await expect(page.locator(".session-item")).toHaveCount(14);
});

test("保存先は、使えない書き方なら前の値に戻す", async ({ page }) => {
  await openProvider(page, "Claude Code");
  const place = page.getByLabel("Claude Code の保存先", { exact: true });
  await place.fill("~/logs");
  await place.press("Enter");
  await expect(place).toHaveValue(/^\/.*\/work\/logs$/);
  const saved = await place.inputValue();
  await place.fill("logs");
  await place.press("Enter");
  await expect(page.locator(".toast")).toContainText("「/」か「~/」で始まる場所");
  await expect(place).toHaveValue(saved);
});

test("保存先を、フォルダを選ぶ画面で決められる", async ({ page, app }) => {
  await openProvider(page, "Claude Code");
  const place = page.getByLabel("Claude Code の保存先", { exact: true });
  const browse = button(page, "Claude Code の保存先: 選択");
  await browse.click();
  await expect(browse).toBeEnabled();
  await expect(place).toHaveValue("");

  // ログそのもののフォルダを選んでも、その上のフォルダにする。
  const { root } = await app.control("pick", { folder: "claude/projects" });
  await saveSettings(page, () => browse.click());
  await expect(place).toHaveValue(`${root}/claude`);
  await app.control("pick", { folder: "work" });
  await saveSettings(page, () => browse.click());
  await expect(place).toHaveValue(`${root}/work`);
  await expect(place).toHaveAttribute("placeholder", "~");
});

test("プロバイダーに、ログインの状態と版が出て、監視するツールを選べる", async ({ page, app }) => {
  const count = async () => Number(await page.locator(".session-count").textContent());
  await row(page, "run").waitFor();
  const before = await count();
  await openSettings(page, "監視");
  const titles = ["監視", "プロバイダー", "アプリ", "異常検知のしきい値"];
  await expect(page.getByRole("heading", { level: 2 })).toHaveText(titles);
  await expect(provider(page, "Claude Code")).toContainText("ログイン済み v2.1.358");
  await expect(provider(page, "Codex")).toContainText("未ログイン v0.180.0");
  await expect(provider(page, "Antigravity")).toContainText("ログイン済み v1.6.4");
  await expect(provider(page, "Grok Build")).toContainText("未インストール");

  // スイッチを押しても開かず、ほかのところはどこを押しても開閉する。
  const watched = page.getByLabel("Codex を監視");
  await saveSettings(page, () => watched.click());
  const place = page.getByLabel("Codex の保存先", { exact: true });
  await expect(place).toHaveCount(0);
  const head = provider(page, "Codex").locator(".provider-head");
  const { width } = (await head.boundingBox())!;
  const mark = { position: { x: width - 22, y: 29 } };
  for (const at of [mark, { position: { x: width / 2, y: 20 } }]) {
    await head.click(at);
    await expect(place).toBeVisible();
    // 開いた後の矢印でも閉じられる。
    await page.waitForTimeout(200);
    await head.click(mark);
    await expect(place).toHaveCount(0);
  }

  // オフにしたものは、行も、絞り込みの選択肢も出ない。
  await button(page, "セッション").click();
  await expect.poll(count).toBeLessThan(before);
  const tools = await openTools(page);
  await expect(tools.getByLabel("Claude Code")).toBeVisible();
  await expect(tools.getByLabel("Codex")).toHaveCount(0);

  await app.control("restart");
  await page.reload();
  await openSettings(page, "監視");
  await expect(watched).not.toBeChecked();
});

test("別のアカウントの保存先を加え、そのモデルに頼める", async ({ page, app }) => {
  await openProvider(page, "Claude Code");
  const add = button(page, "別のアカウントの保存先");
  const account = page.locator(".provider-field", { hasText: "claude-work" });

  // まだ使っていない場所では、ログインしていないことにする。
  await app.control("pick", { folder: "work/claude-work" });
  await saveSettings(page, () => add.click());
  await expect(account).toContainText("~/claude-work");
  await expect(account).toContainText("フォルダがありません");
  await saveSettings(page, () => button(page, "~/claude-work を外す").click());
  await expect(account).toHaveCount(0);

  // ふだんの保存先は、別のアカウントにできない。
  await app.control("pick", { folder: "claude" });
  await add.click();
  await expect(page.locator(".toast")).toContainText("すでに登録している保存先です");

  const { root } = await app.control("account", { folder: "claude-work" });
  await app.control("pick", { folder: "claude-work" });
  await saveSettings(page, () => add.click());
  await expect(account).toContainText("ログイン済み");

  await button(page, "効果音").click();
  await modelButton(page).click();
  const picker = page.getByRole("dialog", { name: "モデル" });
  await saveSettings(page, () => picker.getByRole("button", { name: "claude-work" }).click());
  await saveSettings(page, () => picker.getByRole("button", { name: "Opus 5.6" }).click());
  await page.keyboard.press("Escape");
  await expect(modelButton(page)).toHaveText("COpus 5.6低claude-work");
  await page.getByLabel("AI に作ってもらう").fill("鈴の音");
  await button(page, "作る").click();
  await expect(page.locator(".toast")).toContainText("ログインの状態と利用枠を確認");
  const { askedTo } = await app.control("state");
  expect(askedTo).toEqual(["claude-code", `${root}/claude-work`, "claude-opus-5-6", "low"]);
});

test("ログインしていないツールに、ブラウザでログインできる", async ({ page, app }) => {
  await openSettings(page, "監視");
  const codex = provider(page, "Codex");
  const login = button(page, "Codex にログイン");
  const cancel = button(page, "Codex のログインをやめる");
  // 2度押しても、始めたばかりのものをやめない。
  await login.dblclick();
  await expect(codex).toContainText("ブラウザでログインしてください");
  await expect(cancel).toHaveText("やめる");

  // ほかの画面を見て戻っても、待っている。
  await button(page, "会話履歴").click();
  await openSettings(page, "監視");
  await expect(cancel).toBeVisible();
  expect((await app.control("state")).waitingLogins).toBe(1);
  await cancel.click();
  await expect(login).toBeVisible();
  await expect(page.locator(".toast")).toBeHidden();
  expect((await app.control("state")).waitingLogins).toBe(0);

  await login.click();
  await app.control("login", { success: false });
  await expect(page.locator(".toast")).toContainText("Codex にログインできませんでした");
  await login.click();
  await app.control("login", { success: true });
  await expect(codex).toContainText("ログイン済み");
  await expect(login).toHaveCount(0);
  await expect(cancel).toHaveCount(0);

  // ログアウトは、開いた中の一番下から、確認してからする。
  const logout = button(page, "Codex からログアウト");
  await expect(logout).toHaveCount(0);
  await codex.locator(".provider-head").click();
  const dialog = page.getByRole("dialog", { name: "Codex からログアウトしますか？" });
  await logout.click();
  await expect(dialog).toContainText("このアカウントを使っているところもログアウトされます");
  await button(dialog, "キャンセル").click();
  await expect(codex).toContainText("ログイン済み");
  await logout.click();
  await button(dialog, "ログアウト").click();
  await expect(codex).toContainText("未ログイン");
  await expect(dialog).toHaveCount(0);
  await expect(logout).toHaveCount(0);
  await login.click();
  await app.control("login", { success: true });
  await expect(codex).toContainText("ログイン済み");

  // できなければ、知らせて元のままにする。
  const agy = provider(page, "Antigravity");
  await agy.locator(".provider-head").click();
  await button(page, "Antigravity からログアウト").click();
  await button(page.getByRole("dialog"), "ログアウト").click();
  await expect(page.locator(".toast")).toContainText("Antigravity からログアウトできませんでした");
  await expect(agy).toContainText("ログイン済み");

  // 入っていないツールと、済んでいるツールには出さない。
  await expect(page.getByRole("button", { name: /にログイン$/ })).toHaveCount(0);
  const { logins } = await app.control("state");
  expect(logins.map(([tool]) => tool)).toEqual(["codex", "codex", "codex", "codex"]);
});

test("加えたばかりのアカウントに、その場でログインして使える", async ({ page, app }) => {
  await openProvider(page, "Claude Code");
  const account = page.locator(".provider-field", { hasText: "work-account" });
  const { root } = await app.control("add", { repo: "work-account" });
  await app.control("pick", { folder: "work/work-account" });
  await saveSettings(page, () => button(page, "別のアカウントの保存先").click());
  await expect(account).toContainText("未ログイン");
  const logouts = page.getByRole("button", { name: /からログアウト$/ });
  await expect(logouts).toHaveAccessibleName("Claude Code からログアウト");
  await button(page, "work-account にログイン").click();
  await expect(account).toContainText("ブラウザでログインしてください");
  await app.control("login", { success: true });
  await expect(account).toContainText("ログイン済み");
  // 「ログアウト」は2つ並べない。
  await expect(logouts).toHaveAccessibleName("work-account からログアウト");
  const { logins } = await app.control("state");
  expect(logins).toEqual([["claude-code", `${root}/work/work-account`]]);

  await button(page, "効果音").click();
  await modelButton(page).click();
  const picker = page.getByRole("dialog", { name: "モデル" });
  await expect(picker.getByRole("button", { name: "work-account" })).toBeVisible();
});

test("ブラウザに出たコードを貼り付けて、ログインを終えられる", async ({ page, app }) => {
  await openProvider(page, "Claude Code");
  await app.control("add", { repo: "work-account" });
  await app.control("pick", { folder: "work/work-account" });
  await saveSettings(page, () => button(page, "別のアカウントの保存先").click());
  const login = button(page, "work-account にログイン");
  const code = page.getByLabel("work-account のコード");
  const send = button(page, "送信");
  await expect(code).toHaveCount(0);
  await login.click();
  await expect(code).toBeFocused();
  await expect(send).toBeDisabled();

  await code.fill("bad-code");
  await send.click();
  await expect(page.locator(".toast")).toContainText("work-account にログインできませんでした");
  await expect(code).toHaveCount(0);

  await login.click();
  // 前に入れたものは残さない。
  await expect(code).toHaveValue("");
  await code.fill("good-code#state");
  await code.press("Enter");
  await expect(page.locator(".provider-field", { hasText: "work-account" })).toContainText(
    "ログイン済み",
  );
  await expect(code).toHaveCount(0);
  expect((await app.control("state")).loginCodes).toEqual(["bad-code", "good-code#state"]);

  // Codex はブラウザだけで終わるので、欄を出さない。
  await button(page, "Codex にログイン").click();
  await expect(provider(page, "Codex")).toContainText("ブラウザでログインしてください");
  await expect(page.getByLabel(/のコード$/)).toHaveCount(0);
});

test("監視するアプリと、一覧に出す期間を選べる", async ({ page }) => {
  const range = page.getByRole("combobox", { name: "一覧に出す期間" });
  const chosen = range.locator("option:checked");
  await expect(chosen).toHaveText("直近24時間");
  await pickTool(page, "Antigravity");
  await expect(page.getByText("該当するセッションはありません。")).toBeVisible();

  // 古い会話は、期間を延ばすと出る。
  await openSettings(page, "監視");
  await saveSettings(page, () => page.getByLabel("一覧に出す期間").selectOption("7日"));
  await button(page, "セッション").click();
  await expect(chosen).toHaveText("直近7日");
  await expect(page.locator(".session-row")).toHaveCount(1);
  await pickTool(page, "ChatGPT");
  await expect(page.locator(".session-row")).toHaveCount(1);
  await (await openTools(page)).getByLabel("全ツール").check();
  await page.keyboard.press("Escape");
  const count = Number(await page.locator(".session-count").textContent());

  // オフにしたアプリは、行も、絞り込みの選択肢も出ない。
  await openSettings(page, "監視");
  const apps = page.locator(".card", { has: page.getByRole("heading", { name: "アプリ" }) });
  // cmux は macOS だけのアプリ
  const names = process.platform === "darwin" ? ["A", "T", "O", "c", "H"] : ["A", "T", "O", "H"];
  await expect(apps.getByRole("switch")).toHaveCount(names.length + 1);
  // 入っているアプリはアイコン、ほかは頭文字
  await expect(apps.locator("img.tool-icon")).toHaveCount(1);
  await expect(apps.locator("span.tool-icon")).toHaveText(names);
  await saveSettings(page, () => apps.getByLabel("ChatGPT").click());
  await button(page, "セッション").click();
  await expect(page.locator(".session-count")).toHaveText(String(count - 1));
  await expect((await openTools(page)).getByLabel("ChatGPT")).toHaveCount(0);
});

test("セッションの画面でも、一覧に出す期間を切り替えられる", async ({ page, app }) => {
  const range = page.getByRole("combobox", { name: "一覧に出す期間" });
  const count = page.locator(".session-count");
  await expect(range).toHaveCount(1);
  await expect(range.locator("option")).toHaveText(
    ["6時間", "12時間", "24時間", "3日", "7日", "14日", "30日"].map((one) => `直近${one}`),
  );
  const before = Number(await count.textContent());

  // 一覧の途中で変えても、先頭から見せる。
  await page.setViewportSize({ width: 1100, height: 420 });
  const list = page.locator(".session-list");
  await list.evaluate((item) => item.scrollTo(0, 300));
  await saveSettings(page, () => range.selectOption("直近7日"));
  await expect(count).toHaveText(String(before + 1));
  expect(await list.evaluate((item) => item.scrollTop)).toBe(0);

  // 見出しのない狭い幅では、下の帯で変える。
  await page.setViewportSize({ width: 400, height: 500 });
  await expect(range).toHaveCount(1);
  await expect(page.locator(".live-state .session-range")).toBeVisible();
  await expect(range).toHaveValue("168");
  await saveSettings(page, () => range.selectOption("直近3日"));

  // 設定の画面と同じ値で、起動し直しても残る。
  await openSettings(page, "監視");
  await expect(range.locator("option:checked")).toHaveText("3日");
  await app.control("restart");
  await page.reload();
  await expect(range).toHaveValue("72");
});

test("入っていないツールとアプリの公式ページを開け、入れて戻るとボタンが消える", async ({
  page,
  app,
}) => {
  await openSettings(page, "監視");
  const download = page.getByRole("button", { name: / をダウンロード$/ });
  const isMac = process.platform === "darwin";
  const names = [
    "Grok Build",
    "OpenCode",
    "Antigravity",
    "T3 Code",
    "Orca",
    ...(isMac ? ["cmux"] : []),
    "Herdr",
  ];
  await expect(download).toHaveCount(names.length);
  for (const [index, name] of names.entries()) {
    const link = download.nth(index);
    await expect(link).toHaveAccessibleName(`${name} をダウンロード`);
    await link.click();
  }
  await expect
    .poll(async () => (await app.control("state")).opened)
    .toEqual(
      [
        "https://docs.grok.com/build/overview",
        "https://opencode.ai/docs",
        "https://antigravity.google/download",
        "https://t3.codes/download",
        "https://orca.dev/download",
        ...(isMac ? ["https://cmux.com/docs/getting-started"] : []),
        "https://herdr.dev/docs/install",
      ].map((url) => `Url("${url}")`),
    );

  // ボタンの有無で、行の高さと、スイッチの位置を変えない。
  const apps = page.locator(".card", { has: page.getByRole("heading", { name: "アプリ" }) });
  const heights = await apps
    .locator(".setting-row")
    .evaluateAll((rows) => rows.map((one) => Math.round(one.clientHeight)));
  expect(new Set(heights).size).toBe(1);

  await app.control("install");
  await page.evaluate(() => dispatchEvent(new Event("focus")));
  await expect(download).toHaveCount(0);
  await expect(provider(page, "Grok Build")).toContainText("未ログイン");
  // OpenCode は、つなぐ会社をターミナルで選ぶ。
  const opencode = provider(page, "OpenCode");
  await expect(opencode).toContainText("未ログイン v2.6.7");
  await expect(opencode.locator("img.tool-icon")).toHaveCount(1);
  await button(page, "OpenCode にログイン").click();
  await expect(opencode).toContainText("ターミナルでログインしてください");
  await button(page, "OpenCode のログインをやめる").click();
  await expect(opencode).toContainText("未ログイン");
  // コマンドで動く Herdr だけは、アイコンがない。
  await expect(apps.locator("span.tool-icon")).toHaveText(["H"]);
});

test("コマンドの場所を決められ、agy と Grok の保存先は変えられない", async ({ page, app }) => {
  await openProvider(page, "Antigravity");
  await expect(page.getByLabel("Antigravity の保存先", { exact: true })).toHaveCount(0);
  const command = page.getByLabel("Antigravity のコマンド", { exact: true });
  await expect(command).toHaveAttribute("placeholder", "~/bin/agy");
  const { root } = await app.control("pick", { folder: "bin/agy" });
  await saveSettings(page, () => button(page, "Antigravity のコマンド: 選択").click());
  await expect(command).toHaveValue(`${root}/bin/agy`);
  await command.fill("");
  await saveSettings(page, () => command.press("Enter"));
  await expect(command).toHaveValue("");
});

test("モデルと考える深さを、アイコンと効果音で別々に選べる", async ({ page, app }) => {
  await openSettings(page, "アイコン");
  await expect(modelButton(page)).toHaveAccessibleName("モデル: Sonnet 5.6 低");
  await modelButton(page).click();
  const picker = page.getByRole("dialog", { name: "モデル" });
  const pick = (name: string) => picker.getByRole("button", { name, exact: true });
  // ログインしていないツールと、頼めないツールは出さない。
  await expect(picker.getByRole("group", { name: "頼むツール" }).getByRole("button")).toHaveText([
    /Claude Code/,
    /Antigravity/,
  ]);
  await expect(pick("Sonnet 5.6")).toHaveAttribute("aria-pressed", "true");
  await expect(pick("Sonnet 5.6")).toBeFocused();
  await expect(picker.getByText("以前のモデル")).toBeVisible();

  // 続けて選べるよう、選んでも閉じない。
  await saveSettings(page, () => pick("Opus 5.5").click());
  await saveSettings(page, () => pick("最大").click());
  await expect(modelButton(page)).toHaveText(/Opus 5\.5最大/);
  // 選べない深さは、そのモデルの標準に替わる。
  const box = (await picker.boundingBox())!;
  await saveSettings(page, () => pick("Haiku 4.5").click());
  await expect(pick("選べません")).toBeDisabled();
  await saveSettings(page, () => pick("Antigravity").click());
  await saveSettings(page, () => pick("Gemini 4 Hydrogen").click());
  await saveSettings(page, () => pick("高").click());
  expect((await picker.boundingBox())!.height).toBe(box.height);
  await page.mouse.click(5, 5);
  await expect(picker).toHaveCount(0);

  await button(page, "効果音").click();
  await expect(modelButton(page)).toHaveAccessibleName("モデル: Sonnet 5.6 低");
  await app.control("restart");
  await page.reload();
  await openSettings(page, "アイコン");
  await expect(modelButton(page)).toHaveAccessibleName("モデル: Gemini 4 Hydrogen 高");
  await page.getByLabel("AI に描いてもらう").fill("猿");
  await button(page, "描いてもらう").click();
  await expect(page.locator(".toast")).toContainText("ログインの状態と利用枠を確認");
  const { askedTo, root } = await app.control("state");
  expect(askedTo).toEqual(["agy", `${root}/gemini`, "gemini-4-hydrogen", "high"]);
});

test("言語を選ぶと、すぐに切り替わる", async ({ page }) => {
  await openSettings(page, "言語");
  await page.getByLabel("表示言語").selectOption("🇺🇸 English");
  await expect(button(page, "Sessions")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
});

for (const [system, sessions] of [
  ["ja-JP", "セッション"],
  ["zh-TW", "工作階段"],
  ["zh-CN", "会话"],
  ["de-DE", "Sessions"],
]) {
  test.describe(system, () => {
    test.use({ args: ["--language", system] });
    test("初回は OS の言語で表示する", async ({ page }) => {
      await expect(button(page, sessions)).toBeVisible();
    });
  });
}

test("効果音を言葉で頼んで作り、使う音を選べる", async ({ page, app }) => {
  const note = { wave: "sine", frequency: 880, endFrequency: 880, start: 0 };
  const answer = { name: "ころりん", notes: [{ ...note, duration: 0.2, attack: 0.01, volume: 1 }] };
  await openSettings(page, "効果音");
  const request = page.getByLabel("AI に作ってもらう");
  await expect(button(page, "作る")).toBeDisabled();
  await request.fill("木琴のような音");

  // 頼んだ先が失敗しても、今の音は変わらない。
  await button(page, "作る").click();
  await expect(page.locator(".toast")).toContainText("ログインの状態と利用枠を確認");
  await expect(request).toHaveValue("木琴のような音");
  await app.control("answer", { answer: { name: "無音", notes: [] } });
  await button(page, "作る").click();
  await expect(page.locator(".toast")).toContainText("書き方を変えて");
  await expect(request).toHaveValue("木琴のような音");

  // Shift を押しながらの Enter は改行で、Enter だけなら頼む。
  await app.control("answer", { answer });
  await request.press("Shift+Enter");
  await request.pressSequentially("短く");
  await expect(request).toHaveValue("木琴のような音\n短く");
  await request.press("Enter");
  const result = page.locator(".creator-result");
  await expect(result).toContainText("「ころりん」ができました。");
  await expect(result.locator(".creator-source")).toHaveText("木琴のような音\n短くSonnet 5.6");
  await expect(request).toHaveValue("");
  let state = await app.control("state");
  expect(state.asked.at(-1)).toContain("木琴のような音\n短く");
  expect(state.soundFile).toBe("candidate.wav");
  await button(page, "試聴").click();
  await expect.poll(async () => (await app.control("state")).soundFile).toBe(null);

  await saveSettings(page, () => button(page, "この音を使う").click());
  await expect(page.getByLabel("鳴らす音")).toHaveValue("custom");
  await app.control("restart");
  await page.reload();
  await openSettings(page, "効果音");
  await expect(page.getByLabel("鳴らす音")).toHaveValue("custom");
  state = await app.control("complete", { session: "run" });
  expect(state.soundFile).toBe("completed.wav");

  // オフにすると、完了しても鳴らない。
  const { sounds } = state;
  await saveSettings(page, () => page.getByLabel("完了時の効果音").click());
  await app.control("prompt", { session: "run" });
  state = await app.control("complete", { session: "run" });
  expect(state.sounds).toBe(sounds);
});

test("作っている間は、頼んだ文を枠に出し、次の文を書ける", async ({ page, app }) => {
  const note = { wave: "sine", frequency: 880, endFrequency: 880, start: 0 };
  const answer = { name: "りん", notes: [{ ...note, duration: 0.2, attack: 0.01, volume: 1 }] };
  await openSettings(page, "効果音");
  const request = page.getByLabel("AI に作ってもらう");
  const result = page.locator(".creator-result");
  const make = button(page, "作る");
  await modelButton(page).waitFor();

  await app.control("answer", { answer });
  let release = await holdCreating(page);
  await request.fill("鈴の音");
  await request.press("Enter");
  await expect(request).toHaveValue("");
  await expect(request).toBeFocused();
  await expect(result).toHaveText(/^鈴の音作っています…Sonnet 5\.6\d\d:\d\d$/);
  // 次の文は書けるが、終わるまでは頼めない。
  await request.pressSequentially("太鼓の音");
  await expect(make).toBeDisabled();
  await request.press("Enter");
  await expect(request).toHaveValue("太鼓の音");
  release();
  await expect(result).toContainText("「りん」ができました。鈴の音");
  await expect(request).toHaveValue("太鼓の音");
  expect((await app.control("state")).asked).toHaveLength(1);

  // 失敗しても、頼んだ文も、書きかけの文も、前の案もなくさない。
  await app.control("answer", { answer: { name: "無音", notes: [] } });
  release = await holdCreating(page);
  await make.click();
  await expect(result).toHaveCount(1);
  await request.fill("笛の音");
  release();
  await expect(result).toHaveText([/^太鼓の音できませんでした$/, /「りん」ができました。/]);
  await expect(request).toHaveValue("笛の音");
  await expect(button(page, "この音を使う")).toBeEnabled();

  // 長い文でも、狭い画面からはみ出さない。
  await app.control("answer", { answer });
  await page.setViewportSize({ width: 360, height: 700 });
  await request.fill("雨の日の窓辺で聞こえるような、静かで長く響く音。".repeat(8));
  await make.click();
  await expect(result).toHaveText(/^もう一度聞く「りん」ができました。雨の日/);
  const { x, width } = (await result.boundingBox())!;
  expect(x + width).toBeLessThanOrEqual(360);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
});

/** 作る返事を止めておく。返った関数を呼ぶと、止めていた分を返す。 */
async function holdCreating(page: Page) {
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.unroute("**/call");
  await page.route("**/call", async (route) => {
    if (route.request().postDataJSON().type.startsWith("create-")) await held;
    await route.continue();
  });
  return release;
}

test("アイコンを言葉で頼んで描いてもらい、直してから使える", async ({ page, app }) => {
  const icon = (name: string) => ({
    name,
    parts: [
      {
        shape: "ellipse",
        ink: "fill",
        width: 2,
        points: [
          { x: 4, y: 4 },
          { x: 20, y: 18 },
        ],
        motions: [{ kind: "move", x: 0, y: 3, amount: 0, cycles: 1, phase: 0 }],
      },
    ],
  });
  await openSettings(page, "アイコン");
  const request = page.getByLabel("AI に描いてもらう");
  await request.fill("跳ねるボール");
  await app.control("answer", { answer: { name: "空", parts: [] } });
  await button(page, "描いてもらう").click();
  await expect(page.locator(".toast")).toContainText("アイコンを描けませんでした");
  await expect(button(page, "今の案を直す")).toHaveCount(0);

  await app.control("answer", { answer: icon("ボール") });
  // 変換を確定する Enter では頼まない。WebKit では keyCode が 229 になる。
  await request.evaluate((field) => {
    const enter = { key: "Enter", bubbles: true, cancelable: true };
    field.dispatchEvent(new KeyboardEvent("keydown", { ...enter, isComposing: true }));
    field.dispatchEvent(new KeyboardEvent("keydown", { ...enter, keyCode: 229 }));
  });
  await expect(request).toBeEnabled();
  expect((await app.control("state")).asked).toHaveLength(1);
  await request.press("Enter");
  await expect(page.getByText("「ボール」ができました。")).toBeVisible();
  const picture = page.getByRole("img", { name: "ボール" });
  await expect(picture).toBeVisible();
  expect(await picture.evaluate((one: HTMLImageElement) => one.naturalWidth)).toBe(96);
  expect((await app.control("state")).trayIcon).toBe("羊");

  await request.fill("もっと大きく");
  await app.control("answer", { answer: icon("大きなボール") });
  await button(page, "今の案を直す").click();
  await expect(page.getByText("「大きなボール」ができました。")).toBeVisible();
  expect((await app.control("state")).asked.at(-1)).toContain('"name":"ボール"');

  await saveSettings(page, () => button(page, "このアイコンを使う").click());
  const choice = page.getByLabel("表示するアイコン: 大きなボール");
  await expect(choice.locator("img")).toBeVisible();
  await app.control("restart");
  await page.reload();
  await openSettings(page, "アイコン");
  await expect(choice.locator("img")).toBeVisible();
  expect((await app.control("state")).trayIcon).toBe("大きなボール");
  // 一覧にも、それぞれの絵を出す。
  await choice.click();
  const icons = page.getByRole("dialog", { name: "表示するアイコン" });
  await expect(icons.getByRole("button")).toHaveText([
    "羊",
    "犬",
    "ペンギン",
    "ロケット",
    "波",
    "大きなボール",
  ]);
  await expect(icons.locator("img")).toHaveCount(5);
  await expect(icons.locator("svg.icon-picture")).toHaveCount(1);
  await expectMotion(icons, process.platform === "darwin");
  if (process.platform === "darwin") {
    await page.keyboard.press("Escape");
    await saveSettings(page, () => page.getByLabel("メニューバーのアイコンを動かす").click());
    await choice.click();
    await expectMotion(icons, false);
  }
  await saveSettings(page, () => button(icons, "波").click());
  await expect(page.getByLabel("表示するアイコン: 波")).toBeVisible();
  expect((await app.control("state")).trayIcon).toBe(null);
  await page.getByLabel("表示するアイコン: 波").click();
  await saveSettings(page, () => button(icons, "羊").click());
  await expect(page.getByLabel("表示するアイコン: 羊")).toBeVisible();
  expect((await app.control("state")).trayIcon).toBe("羊");
});

test("はじめから入っているアイコンと効果音を選べる", async ({ page, app }) => {
  await openSettings(page, "アイコン");
  await page.getByLabel("表示するアイコン: 羊").click();
  const icons = page.getByRole("dialog", { name: "表示するアイコン" });
  await saveSettings(page, () => button(icons, "ペンギン").click());
  expect((await app.control("state")).trayIcon).toBe("ペンギン");

  await openSettings(page, "効果音");
  const sound = page.getByLabel("鳴らす音");
  await expect(sound.locator("option")).toHaveText(["標準", "木琴", "鈴", "ゲームクリア"]);
  await saveSettings(page, () => sound.selectOption("木琴"));
  await button(page, "試聴").click();
  await expect.poll(async () => (await app.control("state")).soundFile).toBe("xylophone.wav");

  await app.control("restart");
  await page.reload();
  await openSettings(page, "アイコン");
  await expect(page.getByLabel("表示するアイコン: ペンギン")).toBeVisible();
  await openSettings(page, "効果音");
  await expect(sound).toHaveValue("xylophone");
  expect((await app.control("complete", { session: "run" })).soundFile).toBe("xylophone.wav");

  await saveSettings(page, () => sound.selectOption("標準"));
  await button(page, "試聴").click();
  await expect.poll(async () => (await app.control("state")).soundFile).toBe(null);
});

test("設定の左のメニューで項目を切り替え、頼みかけの文は残る", async ({ page }) => {
  await button(page, "設定").click();
  const menu = page.getByRole("navigation", { name: "設定の項目" });
  const names = [
    "監視",
    "MCP",
    "通知",
    "言語",
    "起動",
    "効果音",
    "アイコン",
    "アップデート",
    "アプリについて",
  ];
  await expect(menu.getByRole("button")).toHaveText(names);
  await expect(page.getByLabel("応答なし")).toBeVisible();

  await button(page, "効果音").click();
  await expect(button(page, "効果音")).toHaveAttribute("aria-current", "true");
  await expect(page.getByLabel("監視を有効にする")).toBeHidden();
  await page.getByLabel("AI に作ってもらう").fill("鈴の音");
  for (const [name, item] of [
    ["通知", "完了時の OS 通知"],
    ["言語", "表示言語"],
    ["アイコン", "表示するアイコン"],
    ["アップデート", "新しいバージョンを自動で確認"],
  ]) {
    await button(page, name).click();
    await expect(page.getByLabel(item)).toBeVisible();
  }
  await button(page, "効果音").click();
  await expect(page.getByLabel("AI に作ってもらう")).toHaveValue("鈴の音");

  const body = page.locator(".settings-body");
  // メニューは左端から下まで伸び、内容は残りの幅の中央に置く。
  await page.setViewportSize({ width: 1600, height: 760 });
  const side = (await menu.boundingBox())!;
  const content = (await body.boundingBox())!;
  expect([side.x, side.y + side.height]).toEqual([0, 760]);
  expect(content.x + content.width / 2).toBeCloseTo((side.width + 1600) / 2, 0);
  await button(page, "監視").click();
  await page.mouse.move(800, 500);
  await page.mouse.wheel(0, 400);
  await expect.poll(() => body.evaluate((item) => item.scrollTop)).toBeGreaterThan(0);
  expect((await menu.boundingBox())!.y).toBeCloseTo(side.y, 0);
  // 狭い画面では、メニューを上に置く。
  await page.setViewportSize({ width: 360, height: 640 });
  // ホイールのスクロールがまだ続いていることがあるので、2つの位置を同時に測る。
  const gap = await body.evaluate(
    (item) =>
      item.getBoundingClientRect().top -
      item.previousElementSibling!.getBoundingClientRect().bottom,
  );
  expect(gap).toBeGreaterThanOrEqual(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
});

test("横に並ぶボタンと選択欄は、高さが揃う", async ({ page }) => {
  const heights = (scope: string) =>
    page
      .locator(`${scope} :is(button.btn, select, input.field)`)
      .evaluateAll((items) => items.map((item) => item.getBoundingClientRect().height));
  for (const [section, item] of [
    ["アイコン", "描いてもらう"],
    ["効果音", "作る"],
  ]) {
    await openSettings(page, section);
    await expect(button(page, item)).toBeVisible();
    await modelButton(page).waitFor();
    expect(new Set(await heights(".settings-section:not([hidden])"))).toEqual(new Set([30]));
  }
  await button(page, "会話履歴").click();
  await button(page, "再計測").waitFor();
  expect(await heights(".disk-tools")).toEqual([30, 30]);
});

test("アプリについてのリンクを、アプリと同じ言語のページで開く", async ({ page, app }) => {
  await openSettings(page, "アプリについて");
  const link = (name: RegExp) => page.getByRole("button", { name });
  await link(/^公式サイト/).click();
  await link(/^GitHub/).click();
  await link(/^開発者の X/).click();
  await link(/^プライバシーポリシー/).click();
  await link(/^ライセンス/).click();
  await expect
    .poll(async () => (await app.control("state")).opened)
    .toEqual([
      'Url("https://shoherd.pages.dev/ja/")',
      'Url("https://github.com/hukusuke1007/shoherd")',
      'Url("https://x.com/hobbydevelop")',
      'Url("https://shoherd.pages.dev/ja/privacy")',
      'Url("https://github.com/hukusuke1007/shoherd/blob/main/LICENSE")',
    ]);
  await expect(page.locator(".about")).toContainText(/ShoHerd\d+\.\d+\.\d+/);

  await app.control("cannot-open");
  await link(/^GitHub/).click();
  await expect(page.getByRole("status")).toContainText("開けませんでした");
});

test("左上の印を押すと GitHub を開き、右クリックで選んだロゴを zip で保存できる", async ({
  page,
  app,
}) => {
  const brand = button(page, "ShoHerd");
  await brand.click();
  await expect
    .poll(async () => (await app.control("state")).opened)
    .toEqual(['Url("https://github.com/hukusuke1007/shoherd")']);

  // 始めはすべて選んである。1つも選ばなければ、保存できない。
  await brand.click({ button: "right" });
  const menu = page.getByRole("dialog", { name: "ロゴをダウンロード" });
  const save = button(menu, "ダウンロード");
  const choices = menu.getByRole("checkbox");
  await expect(choices).toHaveCount(3);
  for (const one of await choices.all()) await one.uncheck();
  await expect(save).toBeDisabled();
  await menu.getByLabel("背景なしアイコン").check();
  await menu.getByLabel("ロゴ", { exact: true }).check();

  // 保存先を選ばずに閉じたときは、何も知らせない。
  const cancelled = page.waitForResponse(
    (reply) => reply.request().postDataJSON()?.type === "save-logos",
  );
  await save.click();
  await cancelled;
  await expect(menu).toHaveCount(0);
  await expect(page.locator(".toast")).toBeHidden();

  const { root } = await app.control("pick", { folder: "work" });
  await brand.click({ button: "right" });
  await menu.getByLabel("アイコン", { exact: true }).uncheck();
  await save.click();
  await expect(page.locator(".toast")).toHaveText("ロゴを保存しました");
  const names = execFileSync("unzip", ["-Z1", `${root}/work/shoherd-logos.zip`], {
    encoding: "utf8",
  });
  expect(names.trim().split("\n")).toEqual([
    "shoherd-foreground.svg",
    "shoherd-foreground.png",
    "shoherd-logo-white.svg",
    "shoherd-logo-white.png",
    "shoherd-logo-black.svg",
    "shoherd-logo-black.png",
  ]);
});

test("使っているライブラリのライセンスを、開いて読める", async ({ page }) => {
  await openSettings(page, "アプリについて");
  const toggle = page.getByRole("button", { name: /^使用しているライブラリ \d+$/ });
  await toggle.click();
  const list = page.getByRole("list", { name: "使用しているライブラリ" });
  await expect(list.getByRole("button", { name: /^tauri \d/ })).toBeVisible();
  await list.getByRole("button", { name: /^react \d.*MIT$/ }).click();
  await expect(list).toContainText("https://github.com/react/react");
  await expect(list).toContainText("Copyright (c) Meta Platforms, Inc. and affiliates.");
  await toggle.click();
  await expect(list).toHaveCount(0);
});
