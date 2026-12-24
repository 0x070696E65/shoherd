// トレイのメニューに出す状態のアイコンを、一覧の StatusIcon から作る。
// 実行: pnpm --filter desktop icons:status
import { mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

/** メニューでは 18pt に縮まる。その2倍で描く */
const SIZE = 36;
/** 進行中のアイコンを1回転させるコマ数。menu_icons.rs が読み込む数と合わせる */
const FRAMES = 60;
/** メニューの背景は明るい場合も暗い場合もあるので、どちらでも見える色にする */
const COLORS = {
  running: "#3b8eea",
  compacting: "#3b8eea",
  waiting: "#8b7ce0",
  stalled: "#d9902b",
  limited: "#e062a0",
  stopped: "#8e8e98",
  completed: "#2fa870",
  conflict: "#e5606a",
} as const;

const root = fileURLToPath(new URL("../", import.meta.url));
const output = `${root}src-tauri/icons/status`;
await mkdir(`${output}/spin`, { recursive: true });

const vite = await createServer({ root, server: { middlewareMode: true }, appType: "custom" });
const { StatusIcon } = await vite.ssrLoadModule("/src/sessions/StatusIcon.tsx");
const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage();

await page.setViewportSize({ width: SIZE, height: SIZE });

for (const [status, color] of Object.entries(COLORS)) {
  const svg = renderToStaticMarkup(createElement(StatusIcon, { status }));
  const draw = async (name: string, angle: number, extra = "") => {
    await page.setContent(`<style>
      body { margin: 0; height: ${SIZE}px; display: grid; place-items: center; color: ${color}; }
      svg { width: 32px; height: 32px; transform: rotate(${angle}deg); }
      ${extra}
    </style>${svg}`);
    await page.screenshot({ path: `${output}/${name}.png`, omitBackground: true });
  };
  await draw(status, 0);
  if (status === "completed") {
    // 新しく終わったものは塗りつぶして、前からあるものと見分けられるようにする。
    await draw("completed-new", 0, "circle { fill: currentColor; } path { stroke: #fff; }");
  }
  if (status !== "running") continue;
  for (let frame = 0; frame < FRAMES; frame++) {
    await draw(`spin/${String(frame).padStart(2, "0")}`, (360 / FRAMES) * frame);
  }
}

await browser.close();
await vite.close();
