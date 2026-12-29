import { expect, test } from "vitest";
import type { Origin, Session } from "../api";
import { translator } from "../common/i18n";
import { conversationNote, momentOf, placeName, sourceIcon } from "./text";

test("会話をゴミ箱に移すとき、一覧に残るアプリの名前を添える", () => {
  const note = (origin: Origin) => conversationNote({ origin } as Session, translator("ja"));
  expect(note("t3-code")).toContain("再開できなくなります");
  expect(note("t3-code")).toContain("T3 Code の一覧には残ることがあります");
  expect(note("chat-gpt")).toContain("ChatGPT の一覧");
  expect(note("agy-cli")).toContain("agy の一覧");
  // 端末から動かしたものには、残る一覧がない。
  expect(note("claude-cli")).not.toContain("一覧");
  expect(note("cmux")).not.toContain("一覧");
  const opencode = { origin: "opencode-cli", harness: "opencode" } as Session;
  expect(conversationNote(opencode, translator("ja"))).toContain("元に戻せません");
});

test("アイコンだけではどのツールか分からないときは、名前も書く", () => {
  const icons = { appIcons: { "t3-code": "t3.png" }, toolIcons: { "claude-code": "claude.png" } };
  const shown = (origin: Origin, harness = "claude-code") =>
    sourceIcon({ origin, harness } as Session, icons);
  expect(shown("t3-code")).toEqual({ icon: "t3.png", named: false });
  expect(shown("claude-cli")).toEqual({ icon: "claude.png", named: false });
  // 代わりにハーネスのアイコンを出すもの。
  expect(shown("herdr")).toEqual({ icon: "claude.png", named: true });
  // 頭文字だけでは、Claude Code と Codex を見分けられない。
  expect(shown("codex-cli", "codex")).toEqual({ icon: undefined, named: true });
});

test("行を描き直すのは、時刻によって行の内容が変わるときだけ", () => {
  const minute = 60_000;
  const isSame = (session: object, from: number, to: number, paused = false) =>
    momentOf(session as Session, from, paused) === momentOf(session as Session, to, paused);

  const plain = { summary: { kind: "none" }, usage: [] };
  expect(isSame(plain, 5 * minute, 6 * minute - 1)).toBe(true);
  expect(isSame(plain, 6 * minute - 1, 6 * minute)).toBe(false);
  // 出力がない時間は、最後の出力から数えて分が変わる。
  const idle = { summary: { kind: "no-output", since: 30_000 }, usage: [] };
  expect(isSame(idle, 5 * minute, 5 * minute + 29_999)).toBe(true);
  expect(isSame(idle, 5 * minute + 29_999, 5 * minute + 30_000)).toBe(false);
  // 利用上限は、リセットの時刻を過ぎたら消える。
  const limited = { ...plain, usage: [{ resetsAt: 5 * minute + 10_000 }, { resetsAt: null }] };
  expect(isSame(limited, 5 * minute, 5 * minute + 9_999)).toBe(true);
  expect(isSame(limited, 5 * minute + 9_999, 5 * minute + 10_000)).toBe(false);
  // 監視を止めている間は、一覧の時刻がそのまま経過時間になる。
  expect(isSame(plain, 5 * minute, 5 * minute + 1_000, true)).toBe(false);
});

test("プロジェクトを選ばずに始めた会話と、場所を読めなかった会話を見分ける", () => {
  const name = (project: string, hasNoProject: boolean) =>
    placeName({ project, hasNoProject } as Session, translator("ja"));
  expect(name("app", false)).toBe("app");
  expect(name("", true)).toBe("プロジェクト\u200bなし");
  expect(name("", false)).toBe("（場所不明）");
});
