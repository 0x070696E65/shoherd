import { expect, test } from "vitest";
import type { DiskEntry } from "../api";
import { translator } from "../common/i18n";
import { cleanupNote, entryName } from "./text";

test("プロジェクトを選ばずに始めた会話と、場所を読めなかった会話を、別の見出しにする", () => {
  const name = (path: string | null, hasNoProject: boolean) => {
    const entry = { kind: "history", source: "agy", location: "/home/me/agy", path, hasNoProject };
    return entryName(entry as DiskEntry, (full) => full, translator("ja"));
  };
  expect(name("/w/app", false)).toBe("/w/app");
  expect(name(null, true)).toBe(translator("ja")("row.noProject"));
  expect(name(null, false)).toBe("ディレクトリ不明（agy）");
});

test("エージェントが作ったフォルダを移す前に、失うものを伝える", () => {
  const note = (folder: DiskEntry["folder"], source = "codex") => {
    const entry = { kind: "created-folder", source, folder };
    return cleanupNote({ entry: entry as DiskEntry }, translator("ja"));
  };
  expect(note("rebuildable")).toContain("やり直すと、もう一度作られます");
  expect(note("unknown")).toContain("作り直せないものが入っているかもしれません");
  expect(note("worktree")).toMatch(/コミットしていない変更も一緒に.*一覧には残ります。$/);
  expect(note("worktree", "t3-code")).toContain("T3 Code の一覧には残る");
});
