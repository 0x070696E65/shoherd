import { expect, test } from "vitest";
import type { Effort, Maker, Model, Provider } from "../api";
import { accountName, isMissing, makerOf, select } from "./providers";

const model = (id: string, efforts: Effort[], suggested = false): Model => ({
  id,
  name: id,
  efforts,
  defaultEffort: efforts[0] ?? null,
  older: false,
  suggested,
});

const provider = (patch: Partial<Provider>): Provider => ({
  harness: "claude-code",
  home: null,
  path: "/home/me/.claude",
  exists: true,
  foundCommand: null,
  installed: true,
  version: "1.0.0",
  signedIn: true,
  canCreate: true,
  models: [model("opus", ["low", "high"]), model("sonnet", ["low", "high"], true)],
  ...patch,
});

const maker = (patch: Partial<Maker>): Maker => ({
  harness: "claude-code",
  home: null,
  model: null,
  effort: null,
  ...patch,
});

const chosen = (providers: Provider[], saved: Maker | null) => {
  const selection = select(providers, saved);
  return selection && makerOf(selection);
};

test("まだ選んでいなければ、頼める最初のツールの、すすめるモデルにする", () => {
  const codex = provider({ harness: "codex", models: [model("astra", ["medium"], true)] });
  expect(chosen([provider({}), codex], null)).toEqual(maker({ model: "sonnet", effort: "low" }));
  expect(chosen([provider({ signedIn: false }), codex], null)).toEqual(
    maker({ harness: "codex", model: "astra", effort: "medium" }),
  );
  // ログインしているか分からないだけなら、頼んでみる。
  expect(chosen([provider({ signedIn: null })], null)?.model).toBe("sonnet");
});

test("頼めるツールがなければ、何も選ばない", () => {
  const providers = [
    provider({ installed: false }),
    provider({ exists: false, signedIn: false }),
    provider({ harness: "grok", canCreate: false }),
  ];
  expect(select(providers, maker({ harness: "grok" }))).toBeUndefined();
});

test("前に選んだものが使えればそのまま使い、なくなったものだけを替える", () => {
  const work = provider({ home: "/home/me/.claude-work" });
  const saved = maker({ home: work.home, model: "opus", effort: "high" });
  expect(chosen([provider({}), work], saved)).toEqual(saved);
  // アカウントがなくなった。別のアカウントに、前の選択を引き継がない。
  expect(chosen([provider({})], saved)).toEqual(maker({ model: "sonnet", effort: "low" }));
  // モデルと深さがなくなった。
  expect(chosen([work], { ...saved, model: "gone", effort: "max" })).toEqual(
    maker({ home: work.home, model: "sonnet", effort: "low" }),
  );
});

test("モデルの一覧が取れなければ、ツールの標準のモデルに頼む", () => {
  expect(chosen([provider({ models: [] })], maker({ model: "opus", effort: "high" }))).toEqual(
    maker({}),
  );
});

test("加えたアカウントは、フォルダの名前で示す", () => {
  expect(accountName("/home/me/.claude-work")).toBe(".claude-work");
  expect(accountName("/home/me/.claude-work/")).toBe(".claude-work");
});

test("設定で決めた場所にコマンドがないだけなら、入っていないとはみなさない", () => {
  expect(isMissing(provider({}))).toBe(false);
  expect(isMissing(provider({ installed: false }))).toBe(true);
  expect(isMissing(provider({ installed: false, foundCommand: "/opt/bin/claude" }))).toBe(false);
});
