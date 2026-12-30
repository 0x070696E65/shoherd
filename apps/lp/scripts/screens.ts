/** 先頭の窓と見本、README（`docs/images`）に出すアプリの画面を、匿名の見本データから9言語で撮る。何も消さず、本物のデータも読まない。 */
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { chromium, webkit, type Browser, type Page } from "@playwright/test";
import { runnerImport } from "vite";
import type {
  DiskEntry,
  DiskReport,
  Info,
  NetworkReading,
  NetworkRow,
  Origin,
  Session,
  Snapshot,
} from "../../desktop/src/api";
import type * as Copy from "../src/copy";
import { LOCALES, type Locale } from "../src/locales.ts";
import { NETWORK, RUNNING, WINDOW, type Box, type Lives } from "../src/parts/window.ts";

const root = join(import.meta.dirname, "..");
const workspace = join(root, "../..");
const out = join(root, "src/assets/app");
const readme = join(workspace, "docs/images");
/** README に出す窓の大きさと、影のための余白 */
const README = { width: 1100, height: 740 };
const SHADE = { width: README.width + 80, height: README.height + 90 };
const { COPY } = (await runnerImport<typeof Copy>(join(root, "src/copy/index.ts"))).module;

const LANGUAGES: Record<Locale, string> = {
  en: "en-US",
  ja: "ja-JP",
  "zh-Hans": "zh-Hans-CN",
  "zh-Hant": "zh-Hant-TW",
  ko: "ko-KR",
  es: "es-ES",
  fr: "fr-FR",
  it: "it-IT",
  pt: "pt-BR",
};

/** 見本の会話は日本語なので、日本語のほかでは英語にする。長いものから置き換える。 */
const ENGLISH = Object.entries({
  一覧の並べ替えを修正: "Fix sorting in the list",
  型定義を整理: "Clean up type definitions",
  テストを追加: "Add tests",
  "ログイン API を追加しました。": "Added the login API.",
  "ログイン API を追加": "Add a login API",
  "DB の移行方針": "Plan the database migration",
  "既存のデータも移しますか？": "Should I move the existing data too?",
  ログ出力を整理: "Tidy up logging",
  ドキュメントを翻訳: "Translate the docs",
  テストの重複を整理: "Remove duplicate tests",
  "重複を3件まとめました。": "Merged three duplicates.",
  夜間処理を高速化: "Speed up the nightly job",
  開発サーバーを確認: "Check the dev server",
  依存を更新: "Update dependencies",
  検索の結果を絞り込む: "Add filters to search results",
  "絞り込みを追加しました。": "Added the filters.",
  調査結果をまとめて: "Summarize the research notes",
  "まとめました。": "Wrote the summary.",
  ログイン画面の修正: "Fix the login screen",
  検索の速さを計測: "Measure search speed",
  通信を確かめて: "Check how the API is called",
  計測の方法: "how to measure latency",
  設定: "settings",
}).toSorted(([one], [other]) => other.length - one.length);

/** 見本の会話は、ほとんどが Claude Code。使えるツールの幅が伝わるように、開いているアプリを変える。 */
const ORIGINS: Record<string, Origin> = {
  "claude-code:run": "t3-code",
  "claude-code:c1": "cmux",
  "claude-code:c2": "grok-cli",
  "claude-code:t3": "t3-code",
  "claude-code:done": "orca",
  "claude-code:wait": "chat-gpt",
};

const picture = (tool: string) =>
  `data:image/webp;base64,${readFileSync(join(root, `src/assets/tools/${tool}.webp`), "base64")}`;
const TOOL_ICONS: Info["toolIcons"] = {
  "claude-code": picture("claude-code"),
  codex: picture("codex"),
  agy: picture("antigravity"),
  grok: picture("grok-build"),
};
const APP_ICONS: Info["appIcons"] = {
  "t3-code": picture("t3-code"),
  cmux: picture("cmux"),
  orca: picture("orca"),
  "chat-gpt": picture("codex"),
};

/** 見本のファイルは小さいので、割合はそのままで大きさだけ実際の使い方に近づける。 */
const SCALE: Partial<Record<DiskEntry["kind"], number>> = { history: 153_000, memory: 6.5 };
const FOLDERS = 641;
/** 見本のメモリは2件しかないので、作業フォルダごとに足す。大きさは KB */
const MEMORIES: [string, DiskEntry["source"], number, number][] = [
  ["web-ui", "claude-code", 44, 2],
  ["api-server", "claude-code", 36, 4],
  ["search-api", "codex", 27, 1],
  ["shared-lib", "claude-code", 16, 2],
  ["batch", "claude-code", 11, 1],
];

function tidyDisk(report: DiskReport) {
  // 空き容量に、撮った Mac の値を出さない。
  Object.assign(report, { free: 212.4e9, total: 494.4e9 });
  const { entries } = report;
  for (const entry of entries) {
    for (const item of [entry, ...entry.parts]) item.bytes *= SCALE[entry.kind] ?? FOLDERS;
  }
  const memory = entries.find((entry) => entry.kind === "memory" && entry.path !== null);
  if (!memory?.path) return;
  const [home] = memory.path.split(/\/[^/]+$/);
  entries.splice(entries.indexOf(memory), 1);
  for (const [folder, source, kilobytes, count] of MEMORIES) {
    const id = `${memory.id}-${folder}`;
    const path = `${home}/${folder}`;
    entries.push({ ...memory, id, source, count, bytes: kilobytes * 1000, path });
  }
}

/** `all` のほかは進行中の見本で、そのうち終わった会話の数。 */
type Scene = "all" | 0 | 1 | 2 | 3;
/** 進行中の見本に並ぶ会話。このあとに agy の会話が続く。agy の会話の ID は、毎回変わる。 */
const LISTED = ["claude-code:run", "claude-code:c1", "claude-code:t3", "claude-code:c2"];
/** 進行中の見本で終わる会話。終わる順 */
const ENDINGS = [
  { id: "claude-code:t3", lastDuration: 421_000, ja: "直しました。", en: "Fixed it." },
  { id: "claude-code:c1", lastDuration: 182_000, ja: "整理しました。", en: "Cleaned them up." },
  { id: "claude-code:run", lastDuration: 364_000, ja: "修正しました。", en: "Fixed the order." },
];

/** 直近5分の動き。今の合計に、この割合を掛ける。 */
const RECENT = [0.74, 0.86, 0.8, 0.92, 0.7, 0.83, 0.95, 0.88, 0.76, 0.9, 0.97, 0.84, 0.79, 0.93, 1];

function tidyRecent({ sessions, recent }: Snapshot) {
  const sum = (kind: "cpu" | "gpu" | "memory") =>
    sessions.reduce((total, { process }) => total + (process?.[kind] ?? 0), 0);
  const [cpu, gpu, memory] = [sum("cpu"), sum("gpu"), sum("memory")];
  recent.splice(
    0,
    recent.length,
    ...RECENT.map((rate, index) => ({
      cpu: cpu * rate,
      gpu: gpu * RECENT[(index * 4 + 4) % RECENT.length],
      memory: memory * (0.9 + index / 140),
    })),
  );
}

/** 進行中の見本に合わせ、`scene` までの会話を終わらせる。 */
function tidyRunning(session: Session, takenAt: number, scene: number, locale: Locale) {
  Object.assign(session, { status: "running", conflicts: [], delegation: null });
  const order = LISTED.indexOf(session.id);
  session.lastIo = takenAt - (order === -1 ? 9 : 4 + order) * 1000;
  if (order === -1) session.summary = { kind: "thinking" };
  const ended = ENDINGS.slice(0, scene).findIndex(({ id }) => id === session.id);
  if (ended === -1) return;
  const { lastDuration, ja, en } = ENDINGS[ended];
  // あとに終わったものほど、上に並ぶ。
  const finishedAt = takenAt - (scene - 1 - ended) * 1000;
  Object.assign(session, {
    status: "completed",
    summary: { kind: "text", text: locale === "ja" ? ja : en },
    lastIo: finishedAt,
    finishedAt,
    lastDuration,
  });
  if (session.process) session.process.gpu = 0;
}

function tidySessions(snapshot: Snapshot, scene: Scene, locale: Locale) {
  for (const session of snapshot.sessions) {
    session.origin = ORIGINS[session.id] ?? session.origin;
    if (session.origin === "grok-cli") session.harness = "grok";
  }
  if (scene === "all") {
    tidyRecent(snapshot);
    return;
  }
  snapshot.sessions = snapshot.sessions.filter(
    ({ id, harness }) => LISTED.includes(id) || harness === "agy",
  );
  for (const session of snapshot.sessions) {
    tidyRunning(session, snapshot.takenAt, scene, locale);
  }
}

/** 見本で伝えたい相手だけにする。 */
function tidyNetwork(reading: NetworkReading) {
  const isOther = ({ action }: NetworkRow) => action.kind === "other";
  for (const { measured } of reading.rows.filter(isOther)) {
    reading.total--;
    reading.sent -= measured?.sent ?? 0;
    reading.received -= measured?.received ?? 0;
  }
  reading.rows = reading.rows.filter((row) => !isOther(row));
  delete reading.counts.other;
  // 増えて見せる5件が続くように、失敗した通信を、測った中で一番古くする。
  const measured = reading.rows.filter((row) => row.measured);
  const places = measured.map(({ at, measuredFrom }) => ({ at, measuredFrom }));
  measured.sort((one, other) => Number(one.failed) - Number(other.failed));
  const rest = reading.rows.filter((row) => !row.measured);
  for (const [index, row] of measured.entries()) Object.assign(row, places[index]);
  reading.rows = [...measured, ...rest];
}

/** 見本の会話が日本語なのは、日本語の画面だけにする。撮った Mac の一時フォルダも出さない。 */
function tidyText(text: string, locale: Locale) {
  const shown = text
    .replaceAll(" --token ***", "")
    // 通信の相手を、名前を聞いてわかるものにする。
    .replaceAll("mcp.example.com", "mcp.context7.com")
    .replaceAll("www.example.org", "vite.dev")
    .replaceAll(/(\/\.tmp\w+)\/(?!work\b)(\w)/g, "$1/work/.$2");
  if (locale === "ja") return shown;
  return ENGLISH.reduce((rest, [from, to]) => rest.replaceAll(from, to), shown);
}

/** アプリに返す前に、答えを見本に合わせて直す。 */
function tidy(type: string, answer: unknown, scene: Scene, locale: Locale) {
  if (type === "settings") Object.assign(answer as object, { welcomed: true });
  if (type === "info") {
    Object.assign(answer as object, { toolIcons: TOOL_ICONS, appIcons: APP_ICONS });
  }
  if (type === "snapshot") tidySessions(answer as Snapshot, scene, locale);
  if (type === "network") tidyNetwork(answer as NetworkReading);
  if (type === "measure" || type === "disk-report") tidyDisk(answer as DiskReport);
}

/** 見本データのサーバーにつないだアプリの画面を開く。 */
async function open(locale: Locale, engine: Browser) {
  const server = spawn(
    join(workspace, "target/debug/shoherd-e2e"),
    [
      "--dist",
      join(workspace, "apps/desktop/dist"),
      "--until-stdin-closes",
      "--language",
      LANGUAGES[locale],
    ],
    { stdio: ["pipe", "pipe", "inherit"] },
  );
  const line = await new Promise<string>((resolve) => {
    createInterface(server.stdout).once("line", resolve);
  });
  const { url, token } = JSON.parse(line) as { url: string; token: string };
  let scene: Scene = "all";
  const page = await engine.newPage({
    viewport: WINDOW,
    deviceScaleFactor: 2,
    locale: LANGUAGES[locale],
    colorScheme: "dark",
  });
  await page.route("**/call", async (route) => {
    const { type } = route.request().postDataJSON() as { type: string };
    const reply = await route.fetch();
    const result = JSON.parse(tidyText(await reply.text(), locale)) as { ok?: unknown };
    if (result.ok) tidy(type, result.ok, scene, locale);
    await route.fulfill({ response: reply, json: result });
  });
  await page.addInitScript((secret) => {
    const invoke = async (_command: string, { request }: { request: object }) => {
      const reply = await fetch("/call", {
        method: "POST",
        headers: { "x-token": secret },
        body: JSON.stringify(request),
      });
      const result = (await reply.json()) as { ok?: unknown; error?: unknown };
      if ("error" in result) throw new Error(JSON.stringify(result.error));
      return result.ok;
    };
    Object.assign(window, { __TAURI_INTERNALS__: { invoke } });
  }, token);
  await page.goto(url, { waitUntil: "networkidle" });
  await page.locator(".session-item").first().waitFor();
  await page.addStyleTag({ content: LIGHTS });
  /** 見本データを変える。できることは crates/shoherd-e2e にある。 */
  const control = (what: string) =>
    fetch(`${url}control`, {
      method: "POST",
      headers: { "x-token": token },
      body: JSON.stringify({ do: what }),
    });
  /** `size` の窓で開き直し、`next` のセッションの一覧を出す。 */
  const reopen = async (size: typeof WINDOW, next: Scene) => {
    scene = next;
    await page.setViewportSize(size);
    await page.reload({ waitUntil: "networkidle" });
    await page.addStyleTag({ content: LIGHTS });
    // 開き直しても、最後に見た画面が出る。
    await page
      .locator(".app-nav")
      .getByRole("button", { name: COPY[locale].app["nav.sessions"], exact: true })
      .click();
    await page.locator(".session-item").first().waitFor();
  };
  return { page, control, reopen, close: () => server.stdin.end() };
}

/** ブラウザーの画面にはない、窓を閉じるボタンなど */
const LIGHTS = `
.app-nav { padding-left: 96px !important; }
body::after {
  content: ""; position: fixed; left: 20px; top: 21px; width: 12.5px; height: 12.5px;
  border-radius: 50%; background: #ff5f57;
  box-shadow: 20.5px 0 #febc2e, 41px 0 #28c840;
}`;

/** 画面を撮り、WebP で書く。 */
async function shoot(page: Page, path: string) {
  const shot = await page.screenshot({ omitBackground: true });
  const webp = await page.evaluate(async (data) => {
    const image = new Image();
    image.src = `data:image/png;base64,${data}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    canvas.getContext("2d")?.drawImage(image, 0, 0);
    return canvas.toDataURL("image/webp", 0.86).split(",")[1];
  }, shot.toString("base64"));
  writeFileSync(path, webp, "base64");
}

/** この Mac の場所が出ていないことを確かめ、画面が落ち着くのを待つ。 */
async function settle(page: Page, name: string) {
  const [path] = /\/(?:private|Users|var)\/\S+/.exec(await page.locator("body").innerText()) ?? [];
  if (path) throw new Error(`${name} の画面に、この Mac の場所が出ている: ${path}`);
  await page.mouse.move(2, 300);
  await page.waitForTimeout(400);
}

async function save(page: Page, name: string, locale: Locale) {
  await settle(page, name);
  await shoot(page, join(out, `${name}.${locale}.webp`));
}

/** 窓の角を丸め、影を付けて、README の画像にする。 */
async function saveFramed(page: Page, name: string, locale: Locale) {
  await settle(page, name);
  const shot = (await page.screenshot()).toString("base64");
  const frame = await browser.newPage({ viewport: SHADE, deviceScaleFactor: 2 });
  await frame.setContent(`<style>
    body { margin: 0; }
    img {
      display: block; width: ${README.width}px; margin: 30px 40px; border-radius: 12px;
      box-shadow: 0 0 0 1px #ffffff40, 0 0 0 1.5px #0006, 0 14px 30px #00000059;
    }
  </style><img src="data:image/png;base64,${shot}">`);
  await frame.locator("img").evaluate((image: HTMLImageElement) => image.decode());
  await shoot(frame, join(readme, `${name}.${locale}.webp`));
  await frame.close();
}

/** ページの上で動かす所を隠し、その位置を返す。 */
const hideLive = (page: Page) =>
  page.evaluate(() => {
    const boxes = (selector: string) =>
      [...document.querySelectorAll<HTMLElement | SVGElement>(selector)]
        .map((element): [typeof element, Box] => {
          const { x, y, width, height } = element.getBoundingClientRect();
          return [
            element,
            [x, y, width, height].map((value) => Math.round(value * 10) / 10) as Box,
          ];
        })
        .filter(([, [, y]]) => y < 700)
        .map(([element, box]) => {
          element.style.visibility = "hidden";
          return box;
        });
    return {
      spinners: boxes(".session-item.running .state svg"),
      times: boxes(".session-item.running .duration"),
      bars: boxes(".usage-bars"),
    };
  });

/** 進行中の見本で、行が並ぶ範囲。下の端は、一覧がスクロールで切れる所 */
const listBox = (page: Page) =>
  page
    .locator(".session-item")
    .first()
    .evaluate((item): Box => {
      const { x, y, width } = item.getBoundingClientRect();
      let area = item.parentElement;
      while (area && getComputedStyle(area).overflowY !== "auto") area = area.parentElement;
      if (!area) throw new Error("セッションの一覧がスクロールしない");
      return [x, y, width, Math.floor(area.getBoundingClientRect().bottom - y)];
    });

/** 進行中の会話のコンテキストを一番上に出し、「メッセージ」を開く。 */
async function openContext(page: Page, app: Copy.AppText) {
  const session = page.locator('[data-id="claude-code:run"]');
  await session.locator(".metrics").click();
  await page.getByRole("button", { name: app["detail.context"], exact: true }).click();
  await page
    .getByRole("button", { name: new RegExp(`^${app["context.part.messages"]}`) })
    .first()
    .click();
  await session.evaluate((item) => item.scrollIntoView({ block: "start" }));
}

/** 通信をした会話のネットワークの一覧を一番上に出し、1つ目の行の上端の高さを返す。 */
async function openNetwork(page: Page, app: Copy.AppText) {
  const session = page.locator('[data-id="claude-code:net"]');
  await session.locator(".metrics").click();
  await page.getByRole("button", { name: app["detail.network"], exact: true }).click();
  const row = page.locator("button.network-line").first();
  await row.waitFor();
  await session.evaluate((item) => item.scrollIntoView({ block: "start" }));
  const box = await row.boundingBox();
  if (!box) throw new Error("通信の行がない");
  return Math.round(box.y);
}

/** README の画像を撮る。 */
async function shootReadme(locale: Locale) {
  const { page, control, reopen, close } = await open(locale, safari);
  const { app } = COPY[locale];
  await reopen(README, "all");
  await saveFramed(page, "sessions", locale);
  await openContext(page, app);
  await saveFramed(page, "context", locale);
  await control("traffic");
  await reopen(README, "all");
  await openNetwork(page, app);
  // 続いている通信ではなく、グラフの出る、終わったやりとりを開く。
  await page.locator("button.network-line:not(.live)", { hasText: "→" }).first().click();
  await saveFramed(page, "network", locale);
  await page.close();
  close();
}

mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ channel: "chrome" });
// 選択欄の矢印や文字の幅を、アプリの窓と同じにする。
const safari = await webkit.launch();
const lives: Partial<Lives> = {};
for (const locale of LOCALES) {
  const { page, control, reopen, close } = await open(locale, browser);
  const { app } = COPY[locale];
  const tabs: Box[] = [];
  let live: Awaited<ReturnType<typeof hideLive>> | undefined;
  for (const name of ["sessions", "history", "memory", "storage"] as const) {
    const tab = page
      .locator(".app-nav")
      .getByRole("button", { name: app[`nav.${name}`], exact: true });
    const box = await tab.boundingBox();
    if (!box) throw new Error(`${locale} に ${name} のタブがない`);
    tabs.push(
      [box.x, box.y, box.width, box.height].map((value) => Math.round(value * 10) / 10) as Box,
    );
    await tab.click();
    if (name === "sessions") live = await hideLive(page);
    else await page.locator(".disk-row").first().waitFor();
    await save(page, name, locale);
  }
  await reopen(RUNNING, 0);
  const { bars: _, ...running } = { ...(await hideLive(page)), list: await listBox(page) };
  await save(page, "running", locale);
  for (const scene of [1, 2, 3] as const) {
    await reopen(RUNNING, scene);
    await hideLive(page);
    await save(page, `finished-${scene}`, locale);
  }
  await control("traffic");
  await reopen(NETWORK, "all");
  const rows = await openNetwork(page, app);
  if (live) lives[locale] = { tabs, ...live, running, rows };
  await save(page, "network", locale);
  await page.close();
  close();
  await shootReadme(locale);
}
writeFileSync(join(out, "live.json"), `${JSON.stringify(lives, null, 2)}\n`);
await Promise.all([browser.close(), safari.close()]);
