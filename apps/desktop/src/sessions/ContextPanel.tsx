import { useQuery } from "@tanstack/react-query";
import { ChevronDown, RotateCw } from "lucide-react";
import { useState, type ReactNode } from "react";
import { api, type Context, type ContextEntry, type ContextPart, type Session } from "../api";
import { Bone } from "../common/Bone";
import { sleep } from "../common/clock";
import { describeError } from "../common/errors";
import { formatTime, formatTokens, shortenHome } from "../common/format";
import { useT, type Key, type Translator } from "../common/i18n";
import { useToast } from "../common/toast";
import { StatusIcon } from "./StatusIcon";
import { sourceName } from "./text";

interface Props {
  session: Session;
  takenAt: number;
  home: string | null;
  onOpen: (session: Session) => void;
}

/** 読み直しは一瞬で終わる。押したことが分かるように、これだけはインジケーターを出す。 */
const SPIN_MS = 800;

/** 行のすぐ下に開いたとき、一覧の外に隠れないようにする。 */
const reveal = (element: HTMLElement | null) => element?.scrollIntoView({ block: "nearest" });

/** 開いた中身が枠の下に隠れないよう、見えるところまで送る。見出しは枠の外に出さない。 */
const revealBody = (body: HTMLElement | null) => {
  const area = body?.closest(".context-parts");
  const head = body?.previousElementSibling;
  if (!area || !head) return;
  const frame = area.getBoundingClientRect();
  const hidden = body.getBoundingClientRect().bottom - frame.bottom;
  const room = head.getBoundingClientRect().top - frame.top;
  if (hidden > 0) area.scrollTop += Math.min(hidden, room);
  area.scrollIntoView({ block: "nearest" });
};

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
  const [renewing, setRenewing] = useState(false);
  const renew = async () => {
    setRenewing(true);
    await Promise.all([refetch(), sleep(SPIN_MS)]);
    setRenewing(false);
  };
  const isBusy = isFetching || renewing;
  const context = error ? undefined : data?.context;
  /** 読んだ後に会話が進んだ */
  const isOld = data && session.lastIo > data.readAt;
  const note = () => {
    if (error) return t("context.failed", { reason: describeError(error, t) });
    return context
      ? totalText(context, t)
      : t("context.unsupported", { tool: sourceName(session) });
  };

  const title = session.title ?? t("session.untitled");
  return (
    <section
      key={context ? "read" : "reading"}
      ref={reveal}
      className="context-panel"
      aria-label={t("context.show", { title })}
    >
      <p className="context-title">{title}</p>
      {!data && !error ? (
        <PartsSkeleton />
      ) : (
        <>
          {context && <Parts context={context} now={takenAt} home={home} />}
          <div className="context-foot">
            <p>
              <span role="status">{note()}</span>
              {context !== null && (
                <button
                  type="button"
                  className={isOld ? "context-refresh old" : "context-refresh"}
                  aria-label={t("context.refresh")}
                  title={t("context.refresh")}
                  aria-busy={isBusy}
                  disabled={isBusy}
                  onClick={renew}
                >
                  {isBusy ? <StatusIcon status="running" /> : <RotateCw size={13} aria-hidden />}
                </button>
              )}
            </p>
            {context && (
              <button
                type="button"
                className="btn"
                onClick={() =>
                  api
                    .openContext(session.id)
                    .catch((reason) =>
                      toast(t("open.failed", { reason: describeError(reason, t) })),
                    )
                }
              >
                {t("context.open")}
              </button>
            )}
            <button type="button" className="btn main" onClick={() => onOpen(session)}>
              {t("context.openSession")}
            </button>
          </div>
        </>
      )}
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

/** 項目ごとの、名前と説明の長さ（px）。揃いすぎないようにする。 */
const NAMES = [250, 270, 110, 240, 150, 160, 130, 220, 100];

/** 読んでいる間に、項目と同じ場所へ出す形。 */
function PartsSkeleton() {
  const t = useT();
  return (
    <div className="context-parts skeleton" role="status" aria-label={t("context.loading")}>
      {NAMES.map((name) => (
        <div key={name} className="context-head">
          <Bone width="14px" />
          <Bone width={`min(${name}px, 100%)`} />
          <span className="context-bar">
            <Bone width="100%" height="5px" />
          </span>
          <Bone width="44px" />
        </div>
      ))}
    </div>
  );
}

/** 名前と件数だけでは中身が分からない項目の説明。 */
const HINTS: Partial<Record<ContextPart["kind"], Key>> = {
  summary: "context.hint.summary",
  system: "context.hint.system",
  instructions: "context.hint.instructions",
  messages: "context.hint.messages",
};

function Part({ part, largest, ...shown }: Shown & { part: ContextPart; largest: number }) {
  const t = useT();
  const hint = HINTS[part.kind];
  const notes = [partNote(part, t), hint && t(hint)].filter(Boolean);
  const isSent = part.count > 0 && part.kind !== "past-summaries";
  const head = (
    <>
      <span className="context-name">
        {t(`context.part.${part.kind}`)}
        <small>{notes.join(" · ")}</small>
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
  // いくつもあるものは、見出しだけを並べる。
  const isListed = part.count > 1 || ["messages", "past-summaries"].includes(part.kind);
  return (
    <Disclosure className="context-head" head={head}>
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
                  {entry.title && <div className="context-entry">{title}</div>}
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

function partNote({ count }: ContextPart, t: Translator): string {
  if (count === 0) return t("context.missing");
  return count > 1 ? t("context.count", { count }) : "";
}

interface DisclosureProps {
  className: string;
  head: ReactNode;
  children: ReactNode;
}

function Disclosure({ className, head, children }: DisclosureProps) {
  const [open, setOpen] = useState(false);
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
      {open && (
        <div ref={revealBody} className="context-body">
          {children}
        </div>
      )}
    </>
  );
}

function EntryTitle({ entry, now, home }: Shown & { entry: ContextEntry }) {
  const t = useT();
  // 指示ファイルでは、パスが並ぶ。
  const paths = entry.title?.split(", ").map((one) => shortenHome(one, home));
  const title = paths?.join(", ") ?? (entry.author && entry.text?.trimStart().split("\n", 1)[0]);
  return (
    <>
      {entry.author && <b>{t(`context.author.${entry.author}`)}</b>}
      {title && <span>{title}</span>}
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
