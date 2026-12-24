import type { DiskEntry, DiskSource } from "../api";
import { formatTime } from "../common/format";
import type { Translator } from "../common/i18n";

export const SOURCE_NAMES: Record<DiskSource, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  "t3-code": "T3 Code",
};

/** 1つのファイルを指す行か。フォルダと違い、開かずに場所を示す。 */
export const isFile = (entry: DiskEntry) =>
  entry.kind === "created-file" || entry.kind === "sqlite";

/** 行の見出し。`shorten` はホームを `~` にする。 */
export function entryName(entry: DiskEntry, shorten: (path: string) => string, t: Translator) {
  if (entry.path) return shorten(entry.path);
  if (entry.kind === "memory" && entry.source === "codex") return t("disk.shared");
  // 会話メモリは `<ディレクトリを表す名前>/memory` に置かれている。
  const names = entry.location.split("/").filter((name) => name && name !== "memory");
  return t("disk.unknownDirectory", { name: names.at(-1) ?? entry.location });
}

export function entryNote(entry: DiskEntry, now: number, t: Translator): string {
  const parts = [SOURCE_NAMES[entry.source]];
  if (entry.kind === "memory") parts.push(t("disk.files", { count: entry.count }));
  else if (entry.kind === "history") parts.push(t("disk.conversations", { count: entry.count }));
  else parts.push(t(`disk.kind.${entry.kind}`));
  if (entry.title) parts.push(entry.title);
  if (entry.modifiedAt !== null) {
    parts.push(t("disk.updated", { time: formatTime(entry.modifiedAt, now, t.language) }));
  }
  return parts.join(" · ");
}
