import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { test as base, expect, type Locator, type Page } from "@playwright/test";

const ROOT = fileURLToPath(new URL("../../../", import.meta.url));

/** 起きたことの記録。シグナルとゴミ箱は偽物で、本物には何もしない。 */
interface Happened {
  /** メニューバーに出している、作ったアイコンの名前 */
  trayIcon: string | null;
  signals: [number, boolean][];
  trashed: string[];
  opened: string[];
  notified: [string, string][];
  sounds: number;
  /** 最後に鳴らしたファイル。標準の音なら `null` */
  soundFile: string | null;
  /** AI に頼んだ文 */
  asked: string[];
  /** 最後に頼んだツール、別のアカウントの保存先、モデル、深さ */
  askedTo: [string, string | null, string | null, string | null] | null;
  /** ログインを始めたツールと、別のアカウントの保存先 */
  logins: [string, string | null][];
  /** ブラウザで終わるのを待っているログインの数 */
  waitingLogins: number;
  /** MCP に登録したツールと、登録したか（外したなら `false`） */
  registered: [string, boolean][];
  /** 貼り付けて渡したコード */
  loginCodes: string[];
  tray: string;
  /** メニューに出している、更新の項目 */
  trayUpdate: string | null;
  /** 更新して開き直した回数 */
  restarts: number;
  /** 匿名のデータを置いた一時フォルダ */
  root: string;
}

interface App {
  url: string;
  control: (what: string, details?: object) => Promise<Happened>;
}

interface Fixtures {
  /** サーバーに渡す引数 */
  args: string[];
  app: App;
  page: Page;
}

export const test = base.extend<Fixtures>({
  args: [[], { option: true }],

  app: async ({ args }, use) => {
    const server = spawn(
      `${ROOT}target/debug/shoherd-e2e`,
      ["--dist", `${ROOT}apps/desktop/dist`, "--until-stdin-closes", ...args],
      { stdio: ["pipe", "pipe", "inherit"] },
    );
    const line = await new Promise<string>((resolve, reject) => {
      createInterface(server.stdout).once("line", resolve);
      server.once("exit", () => reject(new Error("shoherd-e2e が起動しない")));
      server.once("error", reject);
    });
    const { url, token } = JSON.parse(line) as { url: string; token: string };
    const control = async (what: string, details = {}) => {
      const reply = await fetch(`${url}control`, {
        method: "POST",
        headers: { "x-token": token },
        body: JSON.stringify({ do: what, ...details }),
      });
      return (await reply.json()) as Happened;
    };
    await use(Object.assign({ url, control }, { token }));
    const ended = new Promise((resolve) => server.once("exit", resolve));
    server.stdin.end();
    await ended;
  },

  // Tauri の受け渡しだけを HTTP に置き換える。
  page: async ({ page, app }, use) => {
    const { token } = app as App & { token: string };
    await page.addInitScript((secret) => {
      const invoke = async (_command: string, args: { request: object }) => {
        const reply = await fetch("/call", {
          method: "POST",
          headers: { "x-token": secret },
          body: JSON.stringify(args.request),
        });
        const result = await reply.json();
        if ("error" in result) throw result.error;
        return result.ok;
      };
      Object.assign(window, { __TAURI_INTERNALS__: { invoke } });
    }, token);
    const problems: string[] = [];
    page.on("pageerror", (error) => problems.push(String(error)));
    page.on("console", (message) => {
      if (message.type() === "error") problems.push(message.text());
    });
    await page.goto(app.url);
    await use(page);
    expect(problems).toEqual([]);
  },
});

export { expect };

export const row = (page: Page, id: string) => page.locator(`[data-id$=":${id}"]`);
export const button = (page: Page | Locator, name: string) =>
  page.getByRole("button", { name, exact: true });

/** 画面に知らせる。Rust 側の `window.rs` と同じ形で渡す。 */
export const tell = (page: Page, type: string, detail: object | string | null = null) =>
  page.evaluate(
    (notice) => {
      const inbox = window as { notices?: object[] };
      (inbox.notices ??= []).push(notice);
      dispatchEvent(new Event("notice"));
    },
    { type, detail },
  );

/** 設定画面を開き、左のメニューから項目を選ぶ。 */
export async function openSettings(page: Page, section: string) {
  await button(page, "設定").click();
  await button(page, section).click();
}

/** 設定を変え、保存が終わるまで待つ。画面は保存より先に変わるので、見た目では終わりが分からない。 */
export async function saveSettings(page: Page, change: () => Promise<unknown>) {
  const saved = page.waitForResponse(
    (reply) => reply.request().postDataJSON()?.type === "update-settings",
  );
  await change();
  await saved;
}

export async function openMenu(page: Page, id: string) {
  await row(page, id).hover();
  await row(page, id).locator(".session-more").click();
}

/** ツールの絞り込みを開く。 */
export async function openTools(page: Page) {
  await page.getByRole("button", { name: /^ツール: / }).click();
  return page.getByRole("dialog", { name: "ツール", exact: true });
}

/** すべてのチェックを外してから1つだけ選び、そのツールで絞り込む。 */
export async function pickTool(page: Page, name: string) {
  const menu = await openTools(page);
  const all = menu.getByLabel("全ツール");
  await all.check();
  await all.uncheck();
  await menu.getByLabel(name, { exact: true }).check();
  await page.keyboard.press("Escape");
}

export const titles = (page: Page) => page.locator(".session-title").allTextContents();

/** `type` の返事を止めておく。返った関数を呼ぶと、止めていた分を返す。 */
export async function hold(page: Page, type: string) {
  let answer = () => {};
  const held = new Promise<void>((resolve) => (answer = resolve));
  await page.route("**/call", async (route) => {
    if (route.request().postDataJSON().type === type) await held;
    await route.continue();
  });
  return answer;
}
