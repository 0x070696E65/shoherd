// 一覧の絞り込み、並び替え、集計。画面に触れない計算だけを置く。

import type { App, Info, Session, Settings, SwitchKey } from "../api";

export const STATE_TABS = [
  "all",
  "status:running",
  "status:waiting",
  "status:stalled",
  "conflict",
  "status:limited",
  "status:orphan",
  "status:interrupted",
  "completed",
] as const;
export type StateTab = (typeof STATE_TABS)[number];

/** 実際に作業するエージェント。 */
const HARNESSES = [
  { harness: "claude-code", setting: "claudeCode", name: "Claude Code" },
  { harness: "codex", setting: "codex", name: "Codex" },
  { harness: "agy", setting: "agy", name: "agy" },
  { harness: "grok", setting: "grok", name: "Grok" },
  { harness: "opencode", setting: "opencode", name: "OpenCode" },
] as const;

interface WatchedApp {
  origin: App;
  /** 監視するかの設定 */
  setting: SwitchKey;
  name: string;
}

/** セッションを始めたアプリ。 */
const APPS = [
  { origin: "chat-gpt", setting: "chatGpt", name: "ChatGPT" },
  { origin: "antigravity", setting: "antigravity", name: "Antigravity" },
  { origin: "t3-code", setting: "t3Code", name: "T3 Code" },
  { origin: "orca", setting: "orca", name: "Orca" },
  { origin: "cmux", setting: "cmux", name: "cmux" },
  { origin: "herdr", setting: "herdr", name: "Herdr" },
] as const satisfies WatchedApp[];

/** この OS で使えるアプリ。cmux は macOS にしかない。 */
export const appsOn = (platform: Info["platform"]) =>
  APPS.filter((app) => app.origin !== "cmux" || platform === "macos");

/** 監視しているハーネスとアプリ。 */
export const watchedTools = (settings: Settings, platform: Info["platform"]) => ({
  harnesses: HARNESSES.filter((one) => settings[one.setting]),
  apps: appsOn(platform).filter((app) => settings[app.setting]),
});

/** 絞り込みで、アプリを通さずに動かしたものを指す値 */
export const TERMINAL = "terminal";

/** あれば外し、なければ加える。 */
export const flip = (all: string[], one: string) =>
  all.includes(one) ? all.filter((other) => other !== one) : [...all, one];

/**
 * ツールのチェックを付け外しした後の、外してあるもの。`groups` は欄ごとの選択肢。
 *
 * 一覧には、どちらの欄でも選んであるものだけが出る。すべて外してから1つ選んだときに何も出ないと
 * 困るので、もう一方の欄はすべて選び直す。
 */
export function flipTool(groups: string[][], off: string[], tool: string): string[] {
  if (groups.flat().some((one) => !off.includes(one))) return flip(off, tool);
  return groups.filter((group) => group.includes(tool)).flatMap((group) => flip(group, tool));
}

export const SORTS = ["recent", "project", "status", "cpu", "gpu", "memory", "manual"] as const;
export type Sort = (typeof SORTS)[number];

const isWorking = (s: Session) => s.status === "running" || s.status === "compacting";
export const isProcessing = (s: Session) => isWorking(s) || s.status === "stalled";
const isFinished = (s: Session) => s.status === "completed" || s.status === "stopped";
export const isWarning = (s: Session) =>
  s.status === "orphan" || s.status === "stalled" || s.status === "interrupted";

/** チェックを外したツール（`off`）のものでないか。 */
export function matchesTools({ harness, origin }: Session, off: string[]): boolean {
  const app = APPS.some((one) => one.origin === origin) ? origin : TERMINAL;
  return !off.includes(harness) && !off.includes(app);
}

export function matchesState(session: Session, tab: StateTab): boolean {
  switch (tab) {
    case "all":
      return true;
    case "completed":
      return isFinished(session);
    case "status:running":
      return isWorking(session);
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

const idOf = (s: Session) => s.id;
const newer = (a: Session, b: Session) => b.lastIo - a.lastIo || a.id.localeCompare(b.id);

export function comparator(sort: Sort, manual: string[], language: string) {
  const places = new Map(manual.map((id, index) => [id, index]));
  const place = (s: Session) => places.get(s.id) ?? manual.length;
  return (a: Session, b: Session): number => {
    switch (sort) {
      case "project":
        return a.project.localeCompare(b.project, language) || newer(a, b);
      case "status":
        return statusRank(a) - statusRank(b) || newer(a, b);
      case "cpu":
        return (b.process.cpu ?? -1) - (a.process.cpu ?? -1) || newer(a, b);
      case "gpu":
        return b.process.gpu - a.process.gpu || newer(a, b);
      case "memory":
        return (b.process.memory ?? -1) - (a.process.memory ?? -1) || newer(a, b);
      case "manual":
        return place(a) - place(b) || newer(a, b);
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

/** 終わったものを、順番を保ったまま後ろにまとめる。 */
export function finishedLast(ids: string[], sessions: Map<string, Session>): string[] {
  const finished = (id: string) => {
    const session = sessions.get(id);
    return session !== undefined && isFinished(session);
  };
  return [...ids.filter((id) => !finished(id)), ...ids.filter(finished)];
}

export interface Manual {
  order: string[];
  /** 最後に並べたときの状態。稼働中は0、終わったものは最終更新 */
  marks: Record<string, number>;
}

/** 一覧にないものを覚えておく数 */
const MAX_ABSENT = 500;

/**
 * 「手動」の順番を、今の状態に合わせる。変わらなければ `last` をそのまま返す。
 *
 * 動き出したものは一番上へ移す。終わったものは稼働中のすぐ下に残し、元の位置へは戻さない。
 * 画面を閉じている間に動いて終わったものも、最終更新の違いから見つけて上へ移す。
 * 仕様は specs/ManualOrder.tla。
 */
export function arrangeManual(last: Manual, sessions: Session[]): Manual {
  const places = new Map(last.order.map((id, index) => [id, index]));
  const place = (s: Session) => places.get(s.id) ?? 0;
  const mark = (s: Session) => (isFinished(s) ? s.lastIo : 0);
  const isMoved = (s: Session) => !places.has(s.id) || (last.marks[s.id] ?? mark(s)) !== mark(s);
  const block = (rows: Session[]) => ({
    moved: rows.filter(isMoved).sort(newer).map(idOf),
    kept: rows
      .filter((s) => !isMoved(s))
      .sort((a, b) => place(a) - place(b))
      .map(idOf),
  });
  const active = block(sessions.filter((s) => !isFinished(s)));
  const finished = block(sessions.filter(isFinished));

  // 一覧から消えたものも覚えておき、除外を解いたときや、切ったツールを戻したときに元の位置へ出す。
  const listed = new Set(sessions.map(idOf));
  const absent = last.order.filter((id) => !listed.has(id)).slice(0, MAX_ABSENT);
  const rest = new Set([...finished.kept, ...absent]);
  const order = active.moved.concat(
    active.kept,
    finished.moved,
    last.order.filter((id) => rest.has(id)),
  );

  const marks = Object.fromEntries([
    ...absent.filter((id) => id in last.marks).map((id) => [id, last.marks[id]] as const),
    ...sessions.map((s) => [s.id, mark(s)] as const),
  ]);
  const isSame =
    order.length === last.order.length &&
    order.every((id, index) => id === last.order[index] && marks[id] === last.marks[id]);
  return isSame ? last : { order, marks };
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
  let [cpu, gpu, memory, count] = [0, 0, 0, 0];
  for (const { process } of sessions) {
    if (process.cpu === null || process.memory === null) continue;
    count += 1;
    if (process.state === "shared" && process.pid !== null) {
      if (counted.has(process.pid)) continue;
      counted.add(process.pid);
    }
    cpu += process.cpu;
    gpu += process.gpu;
    memory += process.memory;
  }
  // 1つの GPU を分け合うので、合わせても 100 は超えない。
  return { cpu, gpu: Math.min(gpu, 100), memory, count };
}
