import { expect, test } from "vitest";
import type { Measured, NetworkAction } from "../api";
import { translator } from "../common/i18n";
import {
  actionFacts,
  connectionFacts,
  describe as described,
  failureText,
  formatSeconds,
  modelName,
  protocolName,
} from "./network";

const t = translator("ja");
const model = {
  kind: "model",
  model: "claude-opus-5-6",
  input: 126_000,
  cached: 119_000,
  output: 1800,
  requestId: "req_1",
  failure: null,
} satisfies NetworkAction;

test("モデルの名前は、知っている形だけを読みやすくする", () => {
  expect(modelName("claude-opus-5-6")).toBe("Opus 5.6");
  expect(modelName("claude-sonnet-5-20260101")).toBe("Sonnet 5");
  expect(modelName("claude-haiku-5-5-20260101[1m]")).toBe("Haiku 5.5");
  expect(modelName("gpt-6-codex")).toBe("gpt-6-codex");
});

test("1秒に満たない長さは、決めつけない", () => {
  expect(formatSeconds(0, t)).toBe("<1 秒");
  expect(formatSeconds(420, t)).toBe("0.4 秒");
  expect(formatSeconds(20, t)).toBe("0.1 秒");
  expect(formatSeconds(9960, t)).toBe("10 秒");
  expect(formatSeconds(65_000, t)).toBe("01:05");
});

test("失敗した理由は、分かっている番号だけを言葉にする", () => {
  const failure = { status: null, code: null, attempt: null };
  expect(failureText({ ...failure, status: 529, attempt: 2 }, t)).toEqual([
    "529 混雑",
    "再試行 2 回目",
  ]);
  expect(failureText({ ...failure, status: 429 }, t)).toEqual(["429 上限に到達"]);
  expect(failureText({ ...failure, status: 502 }, t)).toEqual(["502 サーバーのエラー"]);
  expect(failureText({ ...failure, status: 400, code: "bad" }, t)).toEqual(["400 エラー"]);
  expect(failureText({ ...failure, code: "ECONNRESET" }, t)).toEqual(["ECONNRESET 接続エラー"]);
  expect(failureText(failure, t)).toEqual(["エラー"]);
});

test("何の通信かを、1行にする", () => {
  expect(described(model, t)).toEqual({ text: "モデル", note: ["Opus 5.6", "126k → 1.8k"] });
  // 応答が終わるまで、量は分からない。
  const asking = { ...model, input: null, cached: null, output: null };
  expect(described(asking, t).note).toEqual(["Opus 5.6"]);
  const page = { kind: "web", search: false, target: "https://example.com/a" } as const;
  expect(described({ ...page, status: 200 }, t)).toEqual({
    text: "Web 取得",
    note: "example.com/a",
  });
  expect(described({ ...page, status: 404 }, t).text).toBe("Web 取得 404");
  const command = "cat <<'E' | sh\ncurl example.com\nE";
  expect(described({ kind: "command", command }, t).text).toBe("cat <<'E' | sh");
});

test("詳細には、分かっていることだけを並べる", () => {
  const measured: Measured = {
    trips: 1,
    sent: 1,
    received: 1,
    resent: 0,
    rtt: null,
    remotes: ["a:443", "b:443", "c:443", "d:443", "e:443"],
    local: null,
    interface: "en0",
    protocol: "quic6",
    kin: [
      { pid: 2, name: "git" },
      { pid: 1, name: "claude" },
    ],
    shared: false,
    series: { step: 1, values: [] },
  };
  expect(protocolName("tcp4")).toEqual(["TCP", "IPv4"]);
  expect(protocolName("icmp")).toBe("icmp");
  expect(connectionFacts(measured, "command", t)).toEqual([
    ["network.fact.remote", "a:443, b:443, c:443 ほか 2 件"],
    ["network.fact.protocol", ["QUIC", "IPv6"]],
    ["network.fact.process", "git (2) ← claude (1)"],
  ]);
  const shared = { ...measured, trips: 3, resent: 1500, shared: true };
  expect(connectionFacts(shared, "other", t).map(([name]) => name)).toEqual([
    "network.fact.remote",
    "network.fact.protocol",
    "network.fact.resent",
    "network.fact.trips",
    "network.fact.process",
    "network.shared",
  ]);
  const row = { id: "", at: 0, duration: 0, live: false, host: "h", failed: false };
  const facts = actionFacts({ ...row, action: model, measured, measuredFrom: null }, t);
  expect(facts).toContainEqual(["network.fact.input", ["126,000 tokens", "キャッシュ 119,000"]]);
  expect(facts.map(([name]) => name)).not.toContain("network.fact.result");
});
