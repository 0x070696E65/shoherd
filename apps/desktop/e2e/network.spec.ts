import { readFileSync, readdirSync } from "node:fs";
import type { Page } from "@playwright/test";
import { button, expect, hold, row, test } from "./app";

const panel = (page: Page) => page.locator(".session-detail");
const lines = (page: Page) => panel(page).locator("button.network-line");
const line = (page: Page, name: RegExp) => panel(page).getByRole("button", { name });
const expand = (page: Page, id: string) => row(page, id).locator(".metrics").click();

async function openNetwork(page: Page) {
  await expand(page, "net");
  await button(page, "ネットワーク").click();
  await expect(lines(page).first()).toBeVisible();
}

test("通信を新しい順に並べ、押すと詳細を開く", async ({ page, app }) => {
  await app.control("traffic");
  await openNetwork(page);
  // MCP の相手の名前は、設定を読んでから DNS に聞く。
  await expect(panel(page).locator(".network-what")).toHaveText([
    "モデルOpus 5.6",
    "利用状況の送信claude",
    "git push origin main",
    "Web 取得www.example.org/guide",
    "529 混雑 再試行 1 回目",
    "searchdocs",
    "モデルOpus 5.6 42k → 1.8k",
    "Web 検索計測の方法",
    "モデルOpus 5.6 42k → 1.8k",
  ]);
  await expect(lines(page).nth(2)).toContainText("github.com");
  await expect(lines(page).nth(5)).toContainText(/mcp\.example\.com.*1 KB18 KB/);
  await expect(lines(page).first()).toHaveClass(/live/);
  await expect(lines(page).nth(4)).toHaveClass(/failed/);
  // 測り始める前のものには、量を出さない。
  await expect(panel(page).getByText(/^通信量の記録は \d\d:\d\d から$/)).toHaveCount(1);
  await expect(lines(page).nth(7)).toContainText("——");
  await expect(panel(page).locator(".network-sum")).toHaveText("↑ 272 KB↓ 97 KB");
  await expect(panel(page)).toContainText("9 件 直近24時間");

  const reply = line(page, /42k → 1\.8k 92 KB/);
  await reply.click();
  const detail = panel(page).locator(".network-detail");
  await expect(detail).toContainText("192.0.2.10:443");
  await expect(detail).toContainText("claude (90)");
  await expect(detail).toContainText("req_r1");
  // 量は、送った時と受けた時の棒に書く。
  const graph = detail.getByRole("img", { name: "送信と受信の移り変わり" });
  await expect(graph).toHaveText("送信受信92 KB0 秒1 秒6 KB2 秒3 秒4 秒5 秒400 B21 KB6 秒");
  await graph.getByText("6 秒").hover();
  await expect(page.getByRole("tooltip")).toHaveText(
    /^6 秒送信 400 Bここまでの会話42k tokens.*受信 21 KBエージェント確かめました。$/,
  );
  // ほかの行を開いても、閉じない。
  await line(page, /git push/).click();
  await expect(detail).toHaveCount(2);
  await expect(detail.first()).toContainText("git-remote-https (91) ← zsh (92) ← claude (90)");
  // 1秒のうちに終わった通信でも、棒を出す。
  const short = detail.first().getByRole("img");
  await expect(short).toHaveText("送信受信48 KB5 KB0 秒");
  // 1本の線の上に送信、下に受信。
  const [sent, received] = await short
    .locator("i")
    .evaluateAll((bars) => bars.map((bar) => bar.getBoundingClientRect()));
  expect(received.top - sent.bottom).toBeCloseTo(1);
  expect(sent.height).toBeGreaterThan(received.height * 5);
  await reply.click();
  await expect(detail).toHaveCount(1);
});

test("送信と受信の量に合わせると、会話の記録にある内容を見せる", async ({ page, app }) => {
  await app.control("traffic");
  await openNetwork(page);
  const tip = page.getByRole("tooltip");
  const point = (name: RegExp, amount: string) =>
    line(page, name).getByText(amount, { exact: true }).hover();

  const reply = /42k → 1\.8k 92 KB/;
  await point(reply, "92 KB");
  await expect(tip).toHaveText(
    "送信 92 KBここまでの会話42k tokensツールの実行結果WebSearch: 計測の方法結果",
  );
  await point(reply, "27 KB");
  await expect(tip).toHaveText("受信 27 KBエージェント確かめました。");

  await point(/git push/, "48 KB");
  await expect(tip).toHaveText("送信 48 KB渡した内容command: git push origin main");
  await point(/git push/, "5 KB");
  await expect(tip).toHaveText("受信 5 KBコマンドの出力結果");
  await point(/www\.example\.org/, "900 B");
  await expect(tip).toContainText("token=***");

  await point(/利用状況の送信/, "22 KB");
  await expect(tip).toHaveText("送信 22 KB暗号化されていて、中身は見えません");
  await point(/529/, "1 KB");
  await expect(tip).toHaveText("受信 1 KB529 混雑 再試行 1 回目");
  // まだ応答が届いていない依頼。
  await lines(page).first().locator("> :nth-child(6)").hover();
  await expect(tip).toHaveText(/応答を待っています$/);
  // 押せば、これまでと同じように詳細が開く。
  await point(/git push/, "48 KB");
  await line(page, /git push/).click();
  await expect(panel(page).locator(".network-detail")).toBeVisible();
});

test("種類で絞り込める", async ({ page, app }) => {
  await app.control("traffic");
  await openNetwork(page);
  await expect(lines(page)).toHaveCount(9);
  await button(page, "モデル4").click();
  await expect(lines(page)).toHaveCount(4);
  await expect(panel(page)).toContainText("4 件 直近24時間");
  await button(page, "Web2").click();
  await expect(lines(page)).toHaveCount(2);
  await button(page, "すべて9").click();
  await expect(lines(page)).toHaveCount(9);
});

test("新しい通信は、ひとりでに一番上に加わる", async ({ page, app }) => {
  await app.control("traffic");
  await openNetwork(page);
  await expect(lines(page)).toHaveCount(9);
  await line(page, /git push/).click();
  await app.control("request");
  await expect(lines(page)).toHaveCount(10);
  await expect(lines(page).first()).toContainText("crates.io");
  // 開いた詳細は、そのまま残る。
  await expect(panel(page).locator(".network-detail")).toContainText("git-remote-https (91)");
});

test("一覧は決まった高さの中でスクロールし、下まで行くと古いものを続けて出す", async ({
  page,
  app,
}) => {
  await app.control("traffic", { past: 230 });
  await openNetwork(page);
  await expect(panel(page)).toContainText("239 件 直近24時間");
  await expect(lines(page)).toHaveCount(100);
  const list = panel(page).locator(".network-list");
  const height = (await list.boundingBox())!.height;
  expect(height).toBeLessThan(400);
  const outer = page.locator(".session-list");
  await list.scrollIntoViewIfNeeded();
  const place = await outer.evaluate((area) => area.scrollTop);

  const toEnd = () => list.evaluate((area) => area.scrollTo(0, area.scrollHeight));
  await toEnd();
  await expect(lines(page)).toHaveCount(200);
  // 見出しと、外の一覧の位置は動かない。
  await expect(panel(page).locator(".network-head")).toBeInViewport();
  expect(await outer.evaluate((area) => area.scrollTop)).toBe(place);
  expect((await list.boundingBox())!.height).toBe(height);
  // 新しい通信が加わっても、見ていた位置は動かない。
  const at = (await lines(page).nth(99).boundingBox())!.y;
  await app.control("request");
  // 読むのに時間がかかる環境では、その20倍を空けてから読み直す。
  await expect(panel(page)).toContainText("240 件", { timeout: 15_000 });
  await expect
    .poll(async () => Math.abs((await lines(page).nth(100).boundingBox())!.y - at))
    .toBeLessThanOrEqual(1);
  await toEnd();
  await expect(lines(page)).toHaveCount(240);
  await expect(lines(page).last()).toContainText("5 秒");
  // 絞り込むと、始めの分に戻る。
  await button(page, "モデル234").click();
  await expect(lines(page)).toHaveCount(100);
  expect(await list.evaluate((area) => area.scrollTop)).toBe(0);
});

test("選んだタブは、次に開く行でも使う", async ({ page, app }) => {
  await app.control("traffic");
  await openNetwork(page);
  await line(page, /git push/).click();
  // 切り替えても、開いた詳細は閉じない。
  await button(page, "コンテキスト").click();
  await expect(button(page, "コンテキストを開く")).toBeVisible();
  await expect(lines(page).first()).toBeHidden();
  await button(page, "ネットワーク").click();
  await expect(panel(page).locator(".network-detail")).toBeVisible();

  await expand(page, "net");
  await page.reload();
  await expand(page, "done");
  await expect(button(page, "ネットワーク")).toHaveAttribute("aria-pressed", "true");
  await expect(button(page, "エクスポート")).toBeVisible();
  // 一度も測っていなければ、合計を出さない。
  await expect(panel(page).locator(".network-sum")).toHaveCount(0);
});

test("読み込み中は、行の形だけを仮に出す", async ({ page, app }) => {
  await app.control("traffic");
  await expand(page, "net");
  const answer = await hold(page, "network");
  await button(page, "ネットワーク").click();
  await expect(page.getByRole("status", { name: "通信を読み込んでいます…" })).toBeVisible();
  await expect(button(page, "セッションを開く")).toHaveCount(0);
  answer();
  await expect(lines(page).first()).toBeVisible();
});

test("絞り込んでいても、すべての通信をファイルに書き出す", async ({ page, app }) => {
  await app.control("traffic");
  await openNetwork(page);
  await expect(lines(page).nth(5)).toContainText("18 KB");
  await button(page, "MCP1").click();
  // 取り消したときは、何も知らせない。
  const cancelled = page.waitForResponse(
    (reply) => reply.request().postDataJSON()?.type === "export-network",
  );
  await button(page, "エクスポート").click();
  await cancelled;
  const { root } = await app.control("pick", { folder: "work" });
  await expect(page.locator(".toast")).toBeHidden();
  await button(page, "エクスポート").click();
  await expect(page.locator(".toast")).toHaveText("ログを保存しました");
  const name = readdirSync(`${root}/work`).find((file) => file.endsWith(".log"))!;
  expect(name).toMatch(/^network-net-\d{8}-\d{6}\.log$/);
  const text = readFileSync(`${root}/work/${name}`, "utf8");
  const rows = text.split("\n").filter((one) => one && !one.startsWith("#"));
  expect(rows).toHaveLength(9);
  expect(rows[0]).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d\d:\d\d kind=model /);
  expect(text).toContain("kind=mcp host=mcp.example.com sent=1200 received=18400");
  expect(text).not.toContain("abc123");
});
