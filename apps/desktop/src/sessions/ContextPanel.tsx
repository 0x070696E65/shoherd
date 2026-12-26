import { useQuery } from "@tanstack/react-query";
import { ChevronDown } from "lucide-react";
import { useState, type ReactNode } from "react";
import { api, type Context, type ContextEntry, type ContextPart, type Session } from "../api";
import { describeError } from "../common/errors";
import { formatTime, formatTokens, shortenHome } from "../common/format";
import { useT, type Translator } from "../common/i18n";
import { useToast } from "../common/toast";
import { sourceName } from "./text";

interface Props {
  session: Session;
  takenAt: number;
  home: string | null;
  onOpen: (session: Session) => void;
}

/** 行のすぐ下に開いたとき、一覧の外に隠れないようにする。 */
const reveal = (element: HTMLElement | null) => element?.scrollIntoView({ block: "nearest" });

/** 今エージェントに送られている内容。開いた時点のもので、会話が進んだら読み直せる。 */
export function ContextPanel({ session, takenAt, home, onOpen }: Props) {
  const t = useT();
  const toast = useToast();
  const { data, error, isFetching, refetch } = useQuery({
    queryKey: ["context", session.id],
    gcTime: 0,
    queryFn: async () => {
      const readAt = Date.now();
      return { readAt, context: await api.context(session.id) };
    },
  });
  const context = error ? undefined : data?.context;
  const isOld = error !== null || (data?.context && session.lastIo > data.readAt);
  const note = () => {
    if (error) return t("context.failed", { reason: describeError(error, t) });
    if (context) return totalText(context, t);
    return context === null
      ? t("context.unsupported", { tool: sourceName(session) })
      : t("context.loading");
  };

  return (
    <section
      key={context ? "read" : "reading"}
      ref={reveal}
      className="context-panel"
      aria-label={t("context.show", { title: session.title ?? t("session.untitled") })}
    >
      {context && <Parts context={context} now={takenAt} home={home} />}
      <div className="context-foot">
        <span role="status">{note()}</span>
        {isOld && (
          <button type="button" className="btn" disabled={isFetching} onClick={() => refetch()}>
            {t("context.refresh")}
          </button>
        )}
        {context && (
          <button
            type="button"
            className="btn"
            onClick={() =>
              api
                .openContext(session.id)
                .catch((reason) => toast(t("open.failed", { reason: describeError(reason, t) })))
            }
          >
            {t("context.open")}
          </button>
        )}
        <button type="button" className="btn main" onClick={() => onOpen(session)}>
          {t("context.openSession")}
        </button>
      </div>
    </section>
  );
}

function totalText({ tokens, limit }: Context, t: Translator): string {
  const estimate = t("context.estimate");
  if (tokens === null) return estimate;
  const count = formatTokens(tokens);
  const total = limit
    ? t("context.totalOf", { count, limit: formatTokens(limit) })
    : t("context.total", { count });
  return `${total} · ${estimate}`;
}

interface Shown {
  now: number;
  home: string | null;
}

function Parts({ context, ...shown }: Shown & { context: Context }) {
  const largest = Math.max(1, ...context.parts.map((part) => part.tokens));
  return (
    <div className="context-parts">
      {context.parts.map((part) => (
        <Part key={part.kind} part={part} largest={largest} {...shown} />
      ))}
    </div>
  );
}

function Part({ part, largest, ...shown }: Shown & { part: ContextPart; largest: number }) {
  const t = useT();
  const isSent = part.count > 0 && part.kind !== "past-summaries";
  const head = (
    <>
      <span className="context-name">
        {t(`context.part.${part.kind}`)}
        <small>{partNote(part, shown.now, t)}</small>
      </span>
      <span className="context-bar">
        {isSent && <i style={{ width: `${Math.max(2, (part.tokens / largest) * 100)}%` }} />}
      </span>
      <span className="context-size">
        {isSent && t("context.about", { count: formatTokens(part.tokens) })}
      </span>
    </>
  );
  if (!part.entries.length) return <div className="context-head">{head}</div>;
  // 道具は数が多く、1つずつも長いので、名前だけを並べる。
  const isListed = part.kind === "tools" || part.kind === "results";
  return (
    <Disclosure className="context-head" head={head} initially={part.kind === "summary"}>
      <ul className="context-entries">
        {part.entries.map((entry) => {
          const title = <EntryTitle entry={entry} {...shown} />;
          return (
            <li key={entry.id}>
              {isListed ? (
                <Disclosure className="context-entry" head={title}>
                  <EntryText entry={entry} />
                </Disclosure>
              ) : (
                <>
                  {(entry.title || part.count > 1) && <div className="context-entry">{title}</div>}
                  <EntryText entry={entry} />
                </>
              )}
            </li>
          );
        })}
      </ul>
    </Disclosure>
  );
}

function partNote({ kind, count, entries }: ContextPart, now: number, t: Translator): string {
  if (count === 0) return t("context.missing");
  const number = t("context.count", { count });
  if (kind === "messages") return `${number} · ${t("context.messages")}`;
  const at = entries.at(-1)?.at;
  if (kind === "summary" && at) {
    return t("context.compactedAt", { time: formatTime(at, now, t.language) });
  }
  return count > 1 ? number : "";
}

interface DisclosureProps {
  className: string;
  head: ReactNode;
  initially?: boolean;
  children: ReactNode;
}

function Disclosure({ className, head, initially = false, children }: DisclosureProps) {
  const [open, setOpen] = useState(initially);
  return (
    <>
      <button
        type="button"
        className={className}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <ChevronDown size={14} aria-hidden />
        {head}
      </button>
      {open && children}
    </>
  );
}

function EntryTitle({ entry, now, home }: Shown & { entry: ContextEntry }) {
  const t = useT();
  // 指示ファイルでは、パスが並ぶ。
  const title = entry.title?.split(", ").map((one) => shortenHome(one, home));
  return (
    <>
      {title && <span>{title.join(", ")}</span>}
      {entry.at !== null && <time>{formatTime(entry.at, now, t.language)}</time>}
    </>
  );
}

function EntryText({ entry }: { entry: ContextEntry }) {
  const t = useT();
  if (entry.text === null) return <p className="context-note">{t("context.sealed")}</p>;
  return (
    <>
      <pre>{entry.text}</pre>
      {entry.cut && <p className="context-note">{t("context.cut")}</p>}
    </>
  );
}
