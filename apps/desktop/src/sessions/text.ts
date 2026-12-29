// セッションの内容を、画面に出す文にする。

import type { Harness, Info, Origin, Session, Summary, ToolCall, UsageWindow } from "../api";
import { formatTime, plain, present, type Text } from "../common/format";
import type { Key, Translator } from "../common/i18n";

const toolText = (call: ToolCall) => (call.detail ? `${call.name}: ${call.detail}` : call.name);

function summaryText(summary: Summary, now: number, t: Translator): Text {
  switch (summary.kind) {
    case "none":
      return "";
    case "tool":
      return toolText(summary.call);
    case "text":
      return summary.text;
    case "question":
      return t("summary.question", { text: summary.text });
    case "thinking":
      return t("summary.thinking");
    case "compacting":
      return t("summary.compacting");
    case "background-agents":
      return t("summary.agents", { count: summary.count });
    case "background-tasks":
      return t("summary.tasks", { count: summary.count });
    case "no-output": {
      const minutes = Math.floor((now - summary.since) / 60_000);
      return summary.call
        ? t("summary.noOutputAfter", { tool: toolText(summary.call), minutes })
        : t("summary.noOutput", { minutes });
    }
    case "limited": {
      const reasons = {
        usage: "summary.limitUsage",
        rate: "summary.limitRate",
        context: "summary.limitContext",
        unknown: "summary.limitUnknown",
      } satisfies Record<string, Key>;
      const reason = t(reasons[summary.limit]);
      if (summary.resetsAt === null) return reason;
      const time = formatTime(summary.resetsAt, now, t.language);
      return [reason, t("summary.limitReset", { time })];
    }
    case "orphan":
      return [
        t("summary.orphan"),
        summary.leftovers.map((left) => `PID ${left.pid} ${left.command}`).join(", "),
      ];
    case "interrupted":
      return present([
        t("summary.interrupted"),
        summary.last && t("summary.lastTool", { tool: toolText(summary.last) }),
      ]);
    case "stopped-by-user":
      return t("summary.stoppedByUser");
    case "stopped-by-shoherd":
      return t("summary.stoppedByShoherd");
  }
}

/** 行に出す場所の名前。 */
export const placeName = (session: Session, t: Translator) =>
  session.project || t(session.hasNoProject ? "row.noProject" : "row.noWorkspace");

/** 委譲した親を前に付けたサマリー。 */
export function rowSummary(session: Session, now: number, t: Translator): string[] {
  const parts: string[] = [];
  const { delegation } = session;
  if (delegation?.parentTitle) parts.push(t("summary.parent", { title: delegation.parentTitle }));
  return present(parts.concat(summaryText(session.summary, now, t)));
}

/**
 * 時刻のうち、行に出す内容を変える部分。これが同じ間は、行を描き直さなくてよい。
 * 1秒ごとの経過時間は行の中で自分で進むので、含めない。監視を止めると、それも一覧の時刻で止まる。
 */
export function momentOf(session: Session, takenAt: number, paused: boolean): string {
  if (paused) return String(takenAt);
  const { summary } = session;
  const since = summary.kind === "no-output" ? summary.since : 0;
  return `${Math.floor((takenAt - since) / 60_000)} ${currentUsage(session, takenAt).length}`;
}

/** リセットの時刻を過ぎた記録は、もう今の値ではない。 */
export const currentUsage = ({ usage }: Session, now: number): UsageWindow[] =>
  usage.filter((one) => one.resetsAt === null || one.resetsAt > now);

const ORIGIN_NAMES: Record<Exclude<Origin, "unknown">, string> = {
  "claude-cli": "Claude Code CLI",
  "codex-cli": "Codex CLI",
  "chat-gpt": "ChatGPT",
  "t3-code": "T3 Code",
  orca: "Orca",
  cmux: "cmux",
  herdr: "Herdr",
  "agy-cli": "agy",
  antigravity: "Antigravity",
  "grok-cli": "Grok CLI",
  "opencode-cli": "OpenCode",
  "vs-code": "VS Code",
};

const HARNESS_NAMES: Record<Harness, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  agy: "agy",
  grok: "Grok",
  opencode: "OpenCode",
};

const harnessName = (session: Session) => HARNESS_NAMES[session.harness];

export const sourceName = (session: Session) =>
  session.origin === "unknown" ? harnessName(session) : ORIGIN_NAMES[session.origin];

/** ハーネスのアイコンだけで、どこから使っているかが分かるもの */
const PLAIN: Origin[] = [
  "claude-cli",
  "codex-cli",
  "agy-cli",
  "grok-cli",
  "opencode-cli",
  "unknown",
];

/** 行の左端に出すアイコンと、名前も書かないと使っているツールが分からないか。 */
export function sourceIcon(
  { origin, harness }: Session,
  { appIcons, toolIcons }: Pick<Info, "appIcons" | "toolIcons">,
) {
  const app = appIcons[origin];
  const icon = app ?? toolIcons[harness];
  return { icon, named: !icon || (!app && !PLAIN.includes(origin)) };
}

/** 会話を一覧で管理しているアプリ。ログを移しても、アプリの一覧には残る。 */
const KEEPS_THREADS: Origin[] = ["t3-code", "chat-gpt", "orca", "agy-cli", "antigravity"];

/** 会話をゴミ箱に移すと、どうなるか。 */
export function conversationNote(session: Session, t: Translator): string {
  const isPermanent = session.harness === "opencode";
  const note = t(isPermanent ? "cleanup.permanentNote" : "cleanup.sessionNote");
  if (!KEEPS_THREADS.includes(session.origin)) return note;
  return `${note} ${t("cleanup.appNote", { app: sourceName(session) })}`;
}

function windowName(minutes: number | null, t: Translator): string {
  if (minutes === null) return t("limit.other");
  if (minutes === 7 * 24 * 60) return t("limit.week");
  if (minutes >= 24 * 60) return t("limit.days", { count: Math.round(minutes / 1440) });
  return t("limit.hours", { count: Math.round(minutes / 60) });
}

export function limitTitle(session: Session, now: number, t: Translator): string {
  const describe = (one: UsageWindow) => {
    const used = t("limit.window", {
      name: windowName(one.minutes, t),
      percent: Math.round(one.usedPercent),
    });
    if (one.resetsAt === null) return used;
    const time = formatTime(one.resetsAt, now, t.language);
    return `${used} (${t("limit.reset", { time })})`;
  };
  const title = t("limit.title", { tool: harnessName(session) });
  return plain([title, ...session.usage.map(describe)]);
}
