// 一覧の絞り込み、並び替え、集計。画面に触れない計算だけを置く。

import type { Origin, Session } from "../api";

export const STATE_TABS = [
  "all",
  "completed",
  "running",
  "status:running",
  "status:waiting",
  "status:stalled",
  "conflict",
  "status:limited",
  "status:orphan",
  "status:interrupted",
] as const;
export type StateTab = (typeof STATE_TABS)[number];

export const TOOLS = [
  "all",
  "claude",
  "codex",
  "agy",
  "claude-app",
  "chatgpt",
  "antigravity",
  "t3",
  "orca",
  "cmux",
  "herdr",
] as const;
export type Tool = (typeof TOOLS)[number];

export const SORTS = ["recent", "project", "status", "cpu", "memory", "manual"] as const;
export type Sort = (typeof SORTS)[number];

const isWorking = (s: Session) => s.status === "running" || s.status === "compacting";
export const isProcessing = (s: Session) => isWorking(s) || s.status === "stalled";
const isFinished = (s: Session) => s.status === "completed" || s.status === "stopped";
export const isWarning = (s: Session) =>
  s.status === "orphan" || s.status === "stalled" || s.status === "interrupted";

/** セッションを動かしているアプリ。ほかの値は、作業するハーネスを表す */
const TOOL_ORIGINS: Partial<Record<Tool, Origin>> = {
  "claude-app": "claude-desktop",
  chatgpt: "chat-gpt",
  antigravity: "antigravity",
  t3: "t3-code",
  orca: "orca",
  cmux: "cmux",
  herdr: "herdr",
};

export function matchesTool(session: Session, tool: Tool): boolean {
  if (tool === "all") return true;
  const origin = TOOL_ORIGINS[tool];
  if (origin) return session.origin === origin;
  return session.harness === (tool === "claude" ? "claude-code" : tool);
}

export function matchesState(session: Session, tab: StateTab): boolean {
  switch (tab) {
    case "all":
      return true;
    case "completed":
      return isFinished(session);
    case "running":
      return !isFinished(session);
    case "conflict":
      return session.conflicts.length > 0;
    default:
      return tab === `status:${session.status}`;
  }
}

/** 状態順での位置。衝突警告は、元の状態にかかわらず「応答なし」の次に置く。 */
function statusRank(session: Session): number {
  if (session.status === "completed") return 0;
  if (session.status === "stopped") return 1;
  const order = ["working", "waiting", "stalled", "conflict", "limited", "orphan", "interrupted"];
  if (session.conflicts.length) return 2 + order.indexOf("conflict");
  return 2 + order.indexOf(isWorking(session) ? "working" : session.status);
}

export function comparator(sort: Sort, manual: string[], language: string) {
  const newer = (a: Session, b: Session) => b.lastIo - a.lastIo || a.id.localeCompare(b.id);
  const place = new Map(manual.map((id, index) => [id, index]));
  return (a: Session, b: Session): number => {
    switch (sort) {
      case "project":
        return a.project.localeCompare(b.project, language) || newer(a, b);
      case "status":
        return statusRank(a) - statusRank(b) || newer(a, b);
      case "cpu":
        return (b.process.cpu ?? -1) - (a.process.cpu ?? -1) || newer(a, b);
      case "memory":
        return (b.process.memory ?? -1) - (a.process.memory ?? -1) || newer(a, b);
      case "manual": {
        // 並べ替えた後に見つかったセッションは、先頭に新しい順で置く。
        const [left, right] = [place.get(a.id), place.get(b.id)];
        if (left === undefined || right === undefined) {
          return Number(right === undefined) - Number(left === undefined) || newer(a, b);
        }
        return left - right;
      }
      default:
        return newer(a, b);
    }
  };
}

/** 絞り込みで隠れている行の位置は保ち、見えている行の枠の中だけで順番を入れ替える。 */
export function mergeManualOrder(all: string[], visible: string[]): string[] {
  const slots = new Set(visible);
  const queue = visible.filter((id) => all.includes(id));
  return all.map((id) => (slots.has(id) ? (queue.shift() ?? id) : id));
}

/** `id` を、`over` の前か後ろに動かした並び。 */
export function moveNextTo(ids: string[], id: string, over: string, after: boolean): string[] {
  if (id === over || !ids.includes(over)) return ids;
  const rest = ids.filter((item) => item !== id);
  rest.splice(rest.indexOf(over) + Number(after), 0, id);
  return rest.every((item, index) => item === ids[index]) ? ids : rest;
}

/** 使用量の合計。複数のセッションが共有するプロセスは1回だけ数える。 */
export function totalUsage(sessions: Session[]) {
  const counted = new Set<number>();
  let [cpu, memory, count] = [0, 0, 0];
  for (const { process } of sessions) {
    if (process.cpu === null || process.memory === null) continue;
    count += 1;
    if (process.state === "shared" && process.pid !== null) {
      if (counted.has(process.pid)) continue;
      counted.add(process.pid);
    }
    cpu += process.cpu;
    memory += process.memory;
  }
  return { cpu, memory, count };
}

/** 未確認の完了か。`since` より前に終わっていたものは、初回から確認済みとする。 */
export function isUnread(session: Session, seen: Record<string, number>, since: number): boolean {
  return (
    session.status === "completed" &&
    session.finishedAt !== null &&
    session.finishedAt > since &&
    seen[session.id] !== session.finishedAt
  );
}
