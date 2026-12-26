import { expect, test } from "vitest";
import {
  formatCpu,
  formatDuration,
  formatMemory,
  formatSize,
  formatTokens,
  shortenHome,
} from "./format";

test("時間は、1時間以上のときだけ時を付ける", () => {
  expect(formatDuration(-1)).toBe("00:00");
  expect(formatDuration(3_599_999)).toBe("59:59");
  expect(formatDuration(3_600_000)).toBe("01:00:00");
  expect(formatDuration(100 * 3_600_000)).toBe("100:00:00");
});

test("容量は、丸めて1000になるときに次の単位へ上げる", () => {
  expect([999, 1000, 999_400, 999_999, 1_500_000, 12_340_000].map(formatSize)).toEqual([
    ...["999 B", "1 KB", "999 KB", "1 MB", "1.5 MB", "12.3 MB"],
  ]);
});

test("使用量", () => {
  expect([0, 0.4, 1.5, 230].map(formatCpu)).toEqual(["0%", "<1%", "2%", "230%"]);
  expect([200, 1536].map((mb) => formatMemory(mb * 1024 * 1024))).toEqual(["200 MB", "1.5 GB"]);
});

test("トークン数は、書き出すファイルと同じ丸め方をする", () => {
  expect([10, 5240, 9960, 134_200].map(formatTokens)).toEqual(["0.1k", "5.2k", "10k", "134k"]);
});

test("ホームの短縮は、名前の一部が同じだけのパスには使わない", () => {
  expect(shortenHome("/home/a/x", "/home/a")).toBe("~/x");
  expect(shortenHome("/home/ab", "/home/a")).toBe("/home/ab");
  expect(shortenHome("/x", null)).toBe("/x");
});
