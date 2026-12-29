import { expect, test } from "vitest";
import type { Session } from "../api";
import {
  arrangeManual,
  comparator,
  finishedLast,
  flipTool,
  matchesState,
  matchesTools,
  mergeManualOrder,
  moveNextTo,
  totalUsage,
  type Manual,
  type Sort,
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
    unread: false,
    ...changes,
    process: {
      state: "alive",
      pid: null,
      children: 0,
      cpu: null,
      gpu: 0,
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

/** 順番に起きたことを見せ、そのたびの「手動」の並びを返す。 */
function follow(...seen: Session[][]) {
  let manual: Manual = { order: [], marks: {} };
  return seen.map((sessions) => {
    manual = arrangeManual(manual, sessions);
    // 同じ結果をもう一度見ても、並びは変わらない。
    expect(arrangeManual(manual, sessions)).toBe(manual);
    return sorted("manual", sessions, manual.order).join("");
  });
}
const done = (id: string, lastIo: number) => session(id, { status: "completed", lastIo });

test("手動では、動き出したものを一番上へ移し、終わっても元の位置へ戻さない", () => {
  const idle = [done("a", 3), done("b", 2), done("c", 1)];
  const [a, b] = idle;
  expect(
    follow(
      idle,
      [a, b, session("c", { lastIo: 4 })],
      [a, session("b", { lastIo: 6 }), session("c", { lastIo: 5 })],
      // 稼働中のものは、その間に入出力があっても入れ替えない。
      [a, session("b", { lastIo: 7 }), session("c", { lastIo: 8 })],
      // 上にいたものが終わると、稼働中のすぐ下に残る。
      [a, done("b", 9), session("c", { lastIo: 8 })],
      [a, done("b", 9), done("c", 10)],
    ),
  ).toEqual(["abc", "cab", "bca", "bca", "cba", "cba"]);
});

test("手動では、見ていない間に動いて終わったものも上へ移す", () => {
  const [a, b] = [done("a", 3), done("b", 2)];
  expect(follow([a, b, done("c", 1)], [a, b, done("c", 9), done("new", 8)])).toEqual([
    "abc",
    "cnewab",
  ]);
});

test("手動では、一覧から消えていたものを元の位置に戻す", () => {
  const all = [done("a", 3), done("b", 2), session("c")];
  expect(follow(all, [], [all[0]], all)).toEqual(["cab", "", "a", "cab"]);
});

test("状態の記録がない順番は、そのまま引き継ぐ", () => {
  const sessions = [done("a", 3), done("b", 2), session("c", { lastIo: 1 }), done("new", 4)];
  const { order } = arrangeManual({ order: ["b", "gone", "a", "c"], marks: {} }, sessions);
  expect(order).toEqual(["c", "new", "b", "gone", "a"]);
});

test("動かしている間も、終わったものは稼働中のものより下に置く", () => {
  const byId = new Map([done("a", 3), session("b"), done("c", 1)].map((one) => [one.id, one]));
  expect(finishedLast(["a", "b", "c"], byId)).toEqual(["b", "a", "c"]);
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

test("チェックを外したハーネスとアプリのものを除く", () => {
  const app = session("app", { harness: "codex", origin: "chat-gpt" });
  const cli = session("cli", { harness: "codex", origin: "codex-cli" });
  const herdr = session("herdr", { origin: "herdr" });
  const agy = session("agy", { harness: "agy", origin: "agy-cli" });
  const antigravity = session("antigravity", { harness: "agy", origin: "antigravity" });
  const grok = session("grok", { harness: "grok", origin: "grok-cli" });
  const opencode = session("opencode", { harness: "opencode", origin: "opencode-cli" });
  const all = [app, cli, herdr, agy, antigravity, grok, opencode];
  const shown = (...off: string[]) =>
    all.filter((one) => matchesTools(one, off)).map((one) => one.id);
  expect(shown()).toEqual(["app", "cli", "herdr", "agy", "antigravity", "grok", "opencode"]);
  expect(shown("codex")).toEqual(["herdr", "agy", "antigravity", "grok", "opencode"]);
  expect(shown("chat-gpt")).toEqual(["cli", "herdr", "agy", "antigravity", "grok", "opencode"]);
  expect(shown("terminal")).toEqual(["app", "herdr", "antigravity"]);
  expect(shown("agy", "herdr")).toEqual(["app", "cli", "grok", "opencode"]);
});

test("すべて外してから1つ選ぶと、もう一方の欄はすべて選び直す", () => {
  const groups = [
    ["codex", "grok"],
    ["cmux", "terminal"],
  ];
  expect(flipTool(groups, [], "codex")).toEqual(["codex"]);
  expect(flipTool(groups, ["codex", "cmux"], "codex")).toEqual(["cmux"]);
  expect(flipTool(groups, groups.flat(), "codex")).toEqual(["grok"]);
  expect(flipTool(groups, groups.flat(), "cmux")).toEqual(["terminal"]);
  // 片方の欄だけを空にしても、もう一方は変えない。
  expect(flipTool(groups, ["codex"], "grok")).toEqual(["codex", "grok"]);
});

test("停止は「完了」に、圧縮中は「進行中」に入る", () => {
  expect(matchesState(session("a", { status: "stopped" }), "completed")).toBe(true);
  expect(matchesState(session("a", { status: "compacting" }), "status:running")).toBe(true);
  expect(matchesState(session("a", { status: "waiting" }), "status:running")).toBe(false);
});

test("共有するプロセスの使用量は1回だけ数える", () => {
  const shared = { state: "shared", pid: 1, cpu: 10, gpu: 30, memory: 100 } as const;
  const sessions = [
    session("a", { process: shared }),
    session("b", { process: shared }),
    session("c", { process: { pid: 2, cpu: 5, gpu: 20, memory: 50 } }),
    session("d"),
  ];
  expect(totalUsage(sessions)).toEqual({ cpu: 15, gpu: 50, memory: 150, count: 3 });
  const busy = session("e", { process: { pid: 3, cpu: 0, gpu: 90, memory: 0 } });
  expect(totalUsage([...sessions, busy]).gpu).toBe(100);
});
