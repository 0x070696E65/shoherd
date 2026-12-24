// セッションの内容を、画面に出す文にする。

import type { Harness, Origin, Session, Summary, ToolCall, UsageWindow } from "../api";
import { formatTime } from "../common/format";
import type { Key, Translator } from "../common/i18n";

const toolText = (call: ToolCall) => (call.detail ? `${call.name}: ${call.detail}` : call.name);

function summaryText(summary: Summary, now: number, t: Translator): string {
  switch (summary.kind) {
    case "none":
      return "";
    case "tool":
      return toolText(summary.call);
    case "text":
      return summary.text;
    case "question":
      return t("summary.question", { text: summary.text });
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
      return t("summary.limitReset", {
        reason,
        time: formatTime(summary.resetsAt, now, t.language),
      });
    }
    case "orphan":
      return t("summary.orphan", {
        list: summary.leftovers.map((left) => `PID ${left.pid} ${left.command}`).join(", "),
      });
    case "interrupted":
      return summary.last
        ? t("summary.interruptedAfter", { tool: toolText(summary.last) })
        : t("summary.interrupted");
    case "stopped-by-user":
      return t("summary.stoppedByUser");
    case "stopped-by-capataz":
      return t("summary.stoppedByCapataz");
  }
}

/** 委譲の状況を前に付けたサマリー。 */
export function rowSummary(session: Session, now: number, t: Translator): string {
  const parts = [];
  const { delegation } = session;
  if (delegation?.parentTitle) parts.push(t("summary.parent", { title: delegation.parentTitle }));
  if (delegation?.childrenTotal) {
    const { childrenDone: done, childrenTotal: total } = delegation;
    parts.push(t("summary.children", { done, total }));
  }
  parts.push(summaryText(session.summary, now, t));
  return parts.filter(Boolean).join(" · ");
}

const ORIGIN_NAMES: Record<Exclude<Origin, "unknown">, string> = {
  "claude-cli": "Claude Code CLI",
  "claude-desktop": "Claude",
  "codex-cli": "Codex CLI",
  "chat-gpt": "ChatGPT",
  "t3-code": "T3 Code",
  orca: "Orca",
  cmux: "cmux",
  herdr: "Herdr",
  "agy-cli": "agy",
  antigravity: "Antigravity",
  "vs-code": "VS Code",
};

export const HARNESS_NAMES: Record<Harness, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  agy: "agy",
};

const harnessName = (session: Session) => HARNESS_NAMES[session.harness];

export const sourceName = (session: Session) =>
  session.origin === "unknown" ? harnessName(session) : ORIGIN_NAMES[session.origin];

/** 会話を一覧で管理しているアプリ。ログを移しても、アプリの一覧には残る。 */
const KEEPS_THREADS: Origin[] = ["t3-code", "claude-desktop", "chat-gpt", "orca"];

/** 会話をゴミ箱に移すと、どうなるか。 */
export function conversationNote(session: Session, t: Translator): string {
  const note = t("cleanup.sessionNote");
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
  return [title, ...session.usage.map(describe)].join(" · ");
}
