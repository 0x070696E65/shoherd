import type { Measured, ModelFailure, NetworkAction, NetworkKind, NetworkRow } from "../api";
import { formatDuration, formatSize, formatTokens } from "../common/format";
import type { Key, Translator } from "../common/i18n";

/** 通信の向き。画面に並べる順 */
export const SIDES = ["sent", "received"] as const;

/** `claude-opus-5-6` を「Opus 5.6」にする。ほかの名前は、そのまま出す。 */
export function modelName(id: string): string {
  const [, family, major, minor] =
    /^claude-([a-z]+)-(\d{1,2})(?:-(\d{1,2}))?(?:-\d{8})?(?:\[\w+\])?$/.exec(id) ?? [];
  if (!family) return id;
  return `${family[0].toUpperCase()}${family.slice(1)} ${[major, minor].filter(Boolean).join(".")}`;
}

/** 測れる細かさは1秒なので、1秒に満たないものは、長さを決めつけない。 */
export function formatSeconds(milliseconds: number, t: Translator): string {
  if (milliseconds <= 0) return t("network.instant");
  if (milliseconds >= 60_000) return formatDuration(milliseconds);
  const seconds = milliseconds / 1000;
  const digits = seconds < 9.95 ? 1 : 0;
  return t("network.seconds", { count: Math.max(0.1, Number(seconds.toFixed(digits))) });
}

/** 日付の境目を別の行で示すので、時刻だけにする。 */
export const formatClock = (at: number): string =>
  new Date(at).toLocaleTimeString("en-GB", { hour12: false });

function failureKey({ status, code }: ModelFailure): Key {
  if (status === 429) return "network.failure.limit";
  if (status === 529 || status === 503) return "network.failure.busy";
  if (status === 401 || status === 403) return "network.failure.auth";
  if (status !== null && status >= 500) return "network.failure.server";
  return code !== null && status === null ? "network.failure.connection" : "network.failure.other";
}

export function failureText(failure: ModelFailure, t: Translator): string {
  const reason = [failure.status ?? failure.code, t(failureKey(failure))];
  const attempt = failure.attempt && t("network.attempt", { count: failure.attempt });
  return [reason.filter((one) => one !== null).join(" "), attempt].filter(Boolean).join(" · ");
}

interface Description {
  text: string;
  /** 補足 */
  note?: string;
}

/** 何の通信かを1行で表す。 */
export function describe(action: NetworkAction, t: Translator): Description {
  switch (action.kind) {
    case "model": {
      if (action.failure) return { text: failureText(action.failure, t) };
      const { input, output } = action;
      const tokens = input && output && `${formatTokens(input)} → ${formatTokens(output)}`;
      const model = action.model && modelName(action.model);
      return {
        text: t("network.kind.model"),
        note: [model, tokens].filter(Boolean).join(" · "),
      };
    }
    case "mcp":
      return { text: action.tool, note: action.server };
    case "web": {
      const text = t(action.search ? "network.search" : "network.fetch");
      const target = action.target.replace(/^https?:\/\//, "");
      const isFailed = action.status !== null && action.status >= 400;
      return { text: isFailed ? `${text} ${action.status}` : text, note: target };
    }
    case "command":
      return { text: action.command.trim().split("\n", 1)[0] };
    case "other":
      return {
        text: t(action.telemetry ? "network.telemetry" : "network.others"),
        note: action.process,
      };
  }
}

/** `quic6` を「QUIC · IPv6」にする。 */
export const protocolName = (protocol: string): string =>
  protocol.replace(/^([a-z]+)([46])$/, (_, name: string, version: string) => {
    return `${name.toUpperCase()} · IPv${version}`;
  });

/** 詳細に並べる、名前と値。 */
export type Fact = [Key, string];

const facts = (list: [Key, string | null | undefined | false | 0][]): Fact[] =>
  list.filter((fact): fact is Fact => Boolean(fact[1]));

/** 接続先が多いときに、並べる数。 */
const MAX_REMOTES = 3;

export function connectionFacts(measured: Measured, kind: NetworkKind, t: Translator): Fact[] {
  const { remotes, local, protocol, rtt, resent, kin, trips } = measured;
  const rest = remotes.length - MAX_REMOTES;
  const shown = remotes.slice(0, MAX_REMOTES).join(", ");
  return facts([
    ["network.fact.remote", rest > 0 ? t("network.rest", { list: shown, count: rest }) : shown],
    ["network.fact.local", local && [local, measured.interface].filter(Boolean).join(" · ")],
    ["network.fact.protocol", protocolName(protocol)],
    ["network.fact.rtt", rtt !== null && `${rtt.toFixed(1)} ms`],
    ["network.fact.resent", resent && formatSize(resent)],
    // 1つの依頼でも、応答が途切れると2つに分かれて測れることがある。
    ["network.fact.trips", kind !== "model" && trips > 1 && t("network.trips", { count: trips })],
    ["network.fact.process", kin.map(({ pid, name }) => `${name} (${pid})`).join(" ← ")],
    ["network.shared", measured.shared && t("network.sharedNote")],
  ]);
}

export function actionFacts({ action, host }: NetworkRow, t: Translator): Fact[] {
  const tokens = (count: number | null) => count !== null && t("row.tokens", { count });
  switch (action.kind) {
    case "model": {
      const { input, cached } = action;
      const reused = cached && t("network.cached", { count: cached });
      return facts([
        ["network.host", host],
        ["network.fact.result", action.failure && failureText(action.failure, t)],
        ["network.fact.model", action.model],
        ["network.fact.input", [tokens(input), reused].filter(Boolean).join(" · ")],
        ["network.fact.output", tokens(action.output)],
        ["network.fact.request", action.requestId],
      ]);
    }
    case "mcp":
      return facts([
        ["network.host", host],
        ["network.fact.server", action.server],
        ["network.fact.tool", action.tool],
      ]);
    case "web":
      return facts([
        ["network.host", host],
        [action.search ? "network.fact.query" : "network.fact.url", action.target],
        ["network.fact.status", action.status !== null && String(action.status)],
      ]);
    case "command":
      return facts([
        ["network.host", host],
        ["network.kind.command", action.command],
      ]);
    case "other":
      return facts([
        ["network.host", host],
        ["network.what", describe(action, t).text],
      ]);
  }
}
