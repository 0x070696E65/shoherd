import { expect, test } from "vitest";
import type { Session } from "../api";
import {
  comparator,
  isUnread,
  matchesState,
  matchesTool,
  mergeManualOrder,
  moveNextTo,
  totalUsage,
  type Sort,
  type Tool,
} from "./view";

type Changes = Partial<Omit<Session, "process">> & { process?: Partial<Session["process"]> };

function session(id: string, changes: Changes = {}): Session {
  return {
    id,
    harness: "claude-code",
    sessionId: id,
    origin: "terminal",
    title: id,
    status: "running",
    summary: { kind: "none" },
    lastIo: 0,
    turnStartedAt: null,
    finishedAt: null,
    lastDuration: null,
    contextTokens: null,
    usage: [],
    cwd: null,
    worktree: null,
    project: "",
    conflicts: [],
    delegation: null,
    excluded: false,
    color: null,
    ...changes,
    process: {
      state: "alive",
      pid: null,
      children: 0,
      cpu: null,
      memory: null,
      blocked: null,
      ...changes.process,
    },
  } as Session;
}

const sorted = (sort: Sort, sessions: Session[], manual: string[] = []) =>
  [...sessions].sort(comparator(sort, manual, "ja")).map((one) => one.id);

test("状態順は、完了、停止、稼働中、入力待ち、応答なし、衝突、制限、残留、中断", () => {
  const sessions = [
    session("interrupted", { status: "interrupted" }),
    session("orphan", { status: "orphan" }),
    session("limited", { status: "limited" }),
    session("conflict", { status: "running", conflicts: ["x"] }),
    session("stalled", { status: "stalled" }),
    session("waiting", { status: "waiting" }),
    session("compacting", { status: "compacting", lastIo: 1 }),
    session("running", { status: "running", lastIo: 2 }),
    session("stopped", { status: "stopped" }),
    session("completed", { status: "completed", conflicts: ["x"] }),
  ];
  expect(sorted("status", sessions)).toEqual([
    ...["completed", "stopped", "running", "compacting", "waiting"],
    ...["stalled", "conflict", "limited", "orphan", "interrupted"],
  ]);
});

test("使用量の順では、値の分からない行を最後に置く", () => {
  const sessions = [
    session("unknown"),
    session("low", { process: { cpu: 0 } }),
    session("high", { process: { cpu: 50 } }),
  ];
  expect(sorted("cpu", sessions)).toEqual(["high", "low", "unknown"]);
});

test("手動では、並べ替えた後に見つかったセッションを先頭に置く", () => {
  const sessions = [
    session("a"),
    session("b"),
    session("new", { lastIo: 1 }),
    session("newer", { lastIo: 2 }),
  ];
  expect(sorted("manual", sessions, ["b", "a"])).toEqual(["newer", "new", "b", "a"]);
});

test("絞り込み中に並べ替えても、隠れている行の位置は変わらない", () => {
  expect(mergeManualOrder(["a", "x", "b", "y", "c"], ["c", "a", "b"])).toEqual([
    ...["c", "x", "a", "y", "b"],
  ]);
  // 並べ替えている間に一覧から消えた行は無視する。
  expect(mergeManualOrder(["a", "b"], ["b", "gone", "a"])).toEqual(["b", "a"]);
});

test("行を動かす先は、相手の前か後ろ", () => {
  const ids = ["a", "b", "c"];
  expect(moveNextTo(ids, "a", "c", true)).toEqual(["b", "c", "a"]);
  expect(moveNextTo(ids, "c", "a", false)).toEqual(["c", "a", "b"]);
  expect(moveNextTo(ids, "a", "b", false)).toBe(ids);
  expect(moveNextTo(ids, "a", "a", true)).toBe(ids);
});

test("ハーネスで絞ると、どのアプリから動かしたものも入る", () => {
  const app = session("app", { harness: "codex", origin: "chat-gpt" });
  const cli = session("cli", { harness: "codex", origin: "codex-cli" });
  const herdr = session("herdr", { origin: "herdr" });
  const claude = session("claude", { origin: "claude-desktop" });
  const agy = session("agy", { harness: "agy", origin: "agy-cli" });
  const antigravity = session("antigravity", { harness: "agy", origin: "antigravity" });
  const all = [app, cli, herdr, claude, agy, antigravity];
  const shown = (tool: Tool) => all.filter((one) => matchesTool(one, tool)).map((one) => one.id);
  expect(shown("codex")).toEqual(["app", "cli"]);
  expect(shown("claude")).toEqual(["herdr", "claude"]);
  expect(shown("chatgpt")).toEqual(["app"]);
  expect(shown("herdr")).toEqual(["herdr"]);
  expect(shown("claude-app")).toEqual(["claude"]);
  expect(shown("agy")).toEqual(["agy", "antigravity"]);
  expect(shown("antigravity")).toEqual(["antigravity"]);
});

test("停止は「完了」に、終わっていないものはすべて「稼働中」に入る", () => {
  expect(matchesState(session("a", { status: "stopped" }), "completed")).toBe(true);
  expect(matchesState(session("a", { status: "interrupted" }), "running")).toBe(true);
  expect(matchesState(session("a", { status: "completed" }), "running")).toBe(false);
});

test("共有するプロセスの使用量は1回だけ数える", () => {
  const shared = { state: "shared", pid: 1, cpu: 10, memory: 100 } as const;
  const sessions = [
    session("a", { process: shared }),
    session("b", { process: shared }),
    session("c", { process: { pid: 2, cpu: 5, memory: 50 } }),
    session("d"),
  ];
  expect(totalUsage(sessions)).toEqual({ cpu: 15, memory: 150, count: 3 });
});

test("初回より後の完了だけが未確認になり、次の完了でまた未確認になる", () => {
  const done = (finishedAt: number) => session("a", { status: "completed", finishedAt });
  expect(isUnread(done(5), {}, 10)).toBe(false);
  expect(isUnread(done(20), {}, 10)).toBe(true);
  expect(isUnread(done(20), { a: 20 }, 10)).toBe(false);
  expect(isUnread(done(30), { a: 20 }, 10)).toBe(true);
  expect(isUnread(session("a", { status: "stopped", finishedAt: 20 }), {}, 10)).toBe(false);
});
