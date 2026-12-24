import { expect, test } from "vitest";
import type { Origin, Session } from "../api";
import { translator } from "../common/i18n";
import { conversationNote } from "./text";

test("会話をゴミ箱に移すとき、一覧に残るアプリの名前を添える", () => {
  const note = (origin: Origin) => conversationNote({ origin } as Session, translator("ja"));
  expect(note("t3-code")).toContain("再開できなくなります");
  expect(note("t3-code")).toContain("T3 Code の一覧には残ることがあります");
  expect(note("chat-gpt")).toContain("ChatGPT の一覧");
  // 端末から動かしたものには、残る一覧がない。
  expect(note("claude-cli")).not.toContain("一覧");
  expect(note("cmux")).not.toContain("一覧");
});
