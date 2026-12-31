import type { Translator } from "./i18n";

/** 画面に出す文。分けて並べるものは、`Divided` が線で区切る。 */
export type Text = string | string[];

/** ないものを除く。 */
export const present = (items: (string | null | undefined | false | 0)[]) =>
  items.filter((item): item is string => Boolean(item));

/** 吹き出しや読み上げのように、線を引けない所での並べ方。 */
export const plain = (text: Text) => [text].flat().join(" | ");

/** ファイルマネージャーで開く項目の文。 */
export const filesLabel = (platform: string, t: Translator) =>
  platform === "macos" ? t("menu.openIn", { app: "Finder" }) : t("menu.fileManager");

const MB = 1024 * 1024;
const pad = (value: number) => String(value).padStart(2, "0");

/** 1時間未満は分:秒、それ以上は時:分:秒。 */
export function formatDuration(milliseconds: number): string {
  const seconds = Math.max(0, Math.floor(milliseconds / 1000));
  const hours = Math.floor(seconds / 3600);
  const rest = `${pad(Math.floor(seconds / 60) % 60)}:${pad(seconds % 60)}`;
  return hours ? `${pad(hours)}:${rest}` : rest;
}

export function formatMemory(bytes: number): string {
  const mb = bytes / MB;
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`;
}

export function formatCpu(percent: number): string {
  return percent > 0 && percent < 1 ? "<1%" : `${Math.round(percent)}%`;
}

/** 「5.2k」のような、おおよそのトークン数。 */
export function formatTokens(tokens: number): string {
  const count = Math.max(0.1, tokens / 1000);
  return `${count.toFixed(count < 9.95 ? 1 : 0)}k`;
}

/** Finder と同じく、1 KB を1000バイトとして数える。 */
export function formatSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1000;
  let unit = 0;
  // 999.9 KB を丸めて「1000 KB」と出さないよう、丸めた後の値で判断する。
  while (Number(value.toFixed(value < 10 ? 2 : 1)) >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${Number(value.toFixed(unit === 0 ? 0 : value < 10 ? 2 : 1))} ${units[unit]}`;
}

/** 今日なら時刻、それより前なら日付と時刻。 */
export function formatTime(at: number, now: number, language: string): string {
  const [date, today] = [new Date(at), new Date(now)];
  const time = { hour: "2-digit", minute: "2-digit" } as const;
  if (date.toDateString() === today.toDateString()) {
    return date.toLocaleTimeString(language, { ...time, second: "2-digit" });
  }
  return date.toLocaleString(language, { month: "numeric", day: "numeric", ...time });
}

/** 「24時間」「3日」のような長さ。 */
export const formatRange = (hours: number, t: Translator): string =>
  hours > 24 && hours % 24 === 0
    ? t("range.days", { count: hours / 24 })
    : t("range.hours", { count: hours });

export function shortenHome(path: string, home: string | null | undefined): string {
  if (home && (path === home || path.startsWith(`${home}/`))) return `~${path.slice(home.length)}`;
  return path;
}
