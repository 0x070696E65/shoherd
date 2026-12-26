import { expect, test } from "vitest";
import type { DiskEntry } from "../api";
import { translator } from "../common/i18n";
import { entryName } from "./text";

test("プロジェクトを選ばずに始めた会話と、場所を読めなかった会話を、別の見出しにする", () => {
  const name = (path: string | null, hasNoProject: boolean) => {
    const entry = { kind: "history", source: "agy", location: "/home/me/agy", path, hasNoProject };
    return entryName(entry as DiskEntry, (full) => full, translator("ja"));
  };
  expect(name("/w/app", false)).toBe("/w/app");
  expect(name(null, true)).toBe(translator("ja")("row.noProject"));
  expect(name(null, false)).toBe("ディレクトリ不明（agy）");
});
