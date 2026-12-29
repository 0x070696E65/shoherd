import type {
  DiskEntry,
  DiskKind,
  DiskPart,
  DiskSource,
  DiskView,
  Info,
  ToolDataKind,
} from "../api";
import { formatTime } from "../common/format";
import type { Translator } from "../common/i18n";

export const SOURCE_NAMES: Record<DiskSource, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  "t3-code": "T3 Code",
  "claude-desktop": "Claude Desktop",
  cmux: "cmux",
  orca: "Orca",
  agy: "Antigravity (agy)",
  grok: "Grok",
  opencode: "OpenCode",
};

type Icons = Pick<Info, "appIcons" | "toolIcons">;

/** Claude Desktop は、Claude Code と同じアプリのアイコンで示す。 */
export function sourceIcon(source: DiskSource, { appIcons, toolIcons }: Icons) {
  if (source === "claude-desktop") return toolIcons["claude-code"];
  return { ...appIcons, ...toolIcons }[source];
}

const HISTORY_SOURCES: DiskSource[] = ["claude-code", "codex", "agy", "grok", "opencode"];

/** 絞り込みで選べるツール。会話履歴では、まだ会話がないものも選べるようにする。 */
export function sourcesOf(view: DiskView, entries: DiskEntry[]): DiskSource[] {
  if (view === "history") return HISTORY_SOURCES;
  return [...new Set(entries.map((entry) => entry.source))];
}

const TOOL_DATA: DiskKind[] = [
  "virtual-machine",
  "program",
  "cache",
  "log",
  "attachment",
  "sqlite",
  "other",
] satisfies ToolDataKind[];

/** ツールが自分で管理しているデータをまとめた行か。 */
export const isToolData = (entry: DiskEntry): entry is DiskEntry & { kind: ToolDataKind } =>
  TOOL_DATA.includes(entry.kind);

/** 行の見出し。`shorten` はホームを `~` にする。 */
export function entryName(entry: DiskEntry, shorten: (path: string) => string, t: Translator) {
  if (isToolData(entry)) return `${SOURCE_NAMES[entry.source]} ${t(`disk.kind.${entry.kind}`)}`;
  if (entry.path) return shorten(entry.path);
  if (entry.hasNoProject) return t("row.noProject");
  if (entry.isShared) return t("disk.shared");
  // エージェントメモリは `<ディレクトリを表す名前>/memory` に置かれている。
  const names = entry.location.split("/").filter((name) => name && name !== "memory");
  return t("disk.unknownDirectory", { name: names.at(-1) ?? entry.location });
}

export function entryNote(
  entry: DiskEntry,
  now: number,
  shorten: (path: string) => string,
  t: Translator,
): string[] {
  const parts: string[] = [];
  if (isToolData(entry)) {
    // 大きいものから2つまで、場所を示す。
    const [first, second] = entry.parts.map((part) => part.name.split("/").at(-1));
    parts.push(entry.count > 1 ? [first, second].join(", ") : shorten(entry.location));
    if (entry.count > 2) parts.push(t("disk.partsMore", { count: entry.count - 2 }));
  } else {
    parts.push(SOURCE_NAMES[entry.source]);
    if (entry.kind === "memory") parts.push(t("disk.files", { count: entry.count }));
    if (entry.kind === "history") parts.push(t("disk.conversations", { count: entry.count }));
  }
  if (entry.title) parts.push(entry.title);
  if (entry.modifiedAt !== null) {
    parts.push(t("disk.updated", { time: formatTime(entry.modifiedAt, now, t.language) }));
  }
  return parts;
}

/** ゴミ箱に移すもの。`part` があれば、行の中のその会話だけ。 */
export interface Cleanup {
  entry: DiskEntry;
  part?: DiskPart;
}

/** 確認画面に出す、移す対象。 */
export function cleanupTarget(
  { entry, part }: Cleanup,
  count: number | undefined,
  shorten: (path: string) => string,
  t: Translator,
): string {
  if (part) return part.title ?? shorten(part.name);
  const path = shorten(entry.location);
  if (entry.kind !== "history") return path;
  return t("cleanup.historyTarget", { path, count: count ?? entry.count });
}

const FOLDER_NOTES = {
  rebuildable: "cleanup.folderNote",
  worktree: "cleanup.worktreeNote",
  unknown: "cleanup.unknownNote",
} as const;

/** ゴミ箱に移せず、完全に消える会話か。会話ごとのファイルがない。 */
export const isPermanent = ({ kind, lock }: DiskEntry) =>
  kind === "history" && lock === "one-by-one";

/** 確認画面に出す、移すとどうなるか。 */
export function cleanupNote({ entry, part }: Cleanup, t: Translator): string {
  if (isPermanent(entry)) return t("cleanup.permanentNote");
  if (entry.kind === "history") {
    const note = t(part ? "cleanup.sessionNote" : "cleanup.historyNote");
    if (entry.source !== "agy") return note;
    // 一覧の DB は agy が管理していて、ShoHerd からは変えない。
    return `${note} ${t("cleanup.appNote", { app: SOURCE_NAMES.agy })}`;
  }
  if (entry.folder) {
    const note = t(FOLDER_NOTES[entry.folder]);
    if (entry.source !== "t3-code") return note;
    // 作業ツリーを使っていたスレッドは、T3 Code に残る。
    return `${note} ${t("cleanup.appNote", { app: SOURCE_NAMES["t3-code"] })}`;
  }
  return entry.isShared
    ? t("cleanup.sharedMemoryNote", { app: SOURCE_NAMES[entry.source] })
    : t("cleanup.memoryNote");
}
