import { useQuery } from "@tanstack/react-query";
import { ChevronDown, RotateCw } from "lucide-react";
import { useState, type ReactNode } from "react";
import {
  api,
  type Context,
  type ContextEntry,
  type ContextPart,
  type ContextReading,
  type Session,
} from "../api";
import { Bone } from "../common/Bone";
import { sleep } from "../common/clock";
import { describeError } from "../common/errors";
import { formatTime, formatTokens, shortenHome } from "../common/format";
import { useT, type Key, type Translator } from "../common/i18n";
import { useToast } from "../common/toast";
import { StatusIcon } from "./StatusIcon";

interface Props {
  session: Session;
  takenAt: number;
  home: string | null;
  /** 監視を止めている */
  paused: boolean;
  onOpen: (session: Session) => void;
}

/** 読み直しは一瞬で終わる。押したことが分かるように、これだけはインジケーターを出す。 */
const SPIN_MS = 800;

/** 閉じた後も、これだけの間は内容を残す。開き直したときは、読み直す間も前の内容を見せる。 */
const KEEP_MS = 10 * 60_000;

/** 開いている間は、一覧と同じ間隔でログを見て、変わっていれば読み直す。 */
const FOLLOW_MS = 2000;

/** 大きなログは、読むのに時間がかかる。次に読むまで、かかった時間のこれだけ倍は空ける。 */
const REST = 20;

interface Content extends ContextReading {
  /** 読むのにかかった時間（ミリ秒） */
  took: number;
}

function useContent(id: string, paused: boolean) {
  return useQuery({
    queryKey: ["context", id],
    gcTime: KEEP_MS,
    refetchOnMount: "always",
    refetchInterval: ({ state: { data } }: { state: { data?: Content } }) =>
      !paused && data ? Math.max(FOLLOW_MS, data.took * REST) : false,
    queryFn: async ({ client, queryKey }): Promise<Content> => {
      const last = client.getQueryData<Content>(queryKey);
      const startedAt = performance.now();
      const reading = await api.context(id, last?.mark);
      return reading ? { ...reading, took: performance.now() - startedAt } : last!;
    },
  });
}

/** 今エージェントに送られている内容。会話が進むと、ひとりでに読み直す。 */
export function ContextPanel({ session, takenAt, home, paused, onOpen }: Props) {
  const t = useT();
  const toast = useToast();
  const { data, error, isFetchedAfterMount, refetch } = useContent(session.id, paused);
  const [renewing, setRenewing] = useState(false);
  const renew = async () => {
    setRenewing(true);
    await Promise.all([refetch(), sleep(SPIN_MS)]);
    setRenewing(false);
  };
  // ひとりでに読み直すときは、何も出さない。
  const isBusy = renewing || !isFetchedAfterMount;
  const context = error ? undefined : data?.context;
  const note = () => {
    if (error) return t("context.failed", { reason: describeError(error, t) });
    return context && totalText(context, t);
  };

  const title = session.title ?? t("session.untitled");
  return (
    <section className="context-panel" aria-label={t("context.show", { title })}>
      <p className="context-title">{title}</p>
      {!data && !error ? (
        <PartsSkeleton />
      ) : (
        <>
          {context && <Parts context={context} now={takenAt} home={home} />}
          <div className="context-foot">
            <p>
              <span role="status">{note()}</span>
              <button
                type="button"
                className="context-refresh"
                aria-label={t("context.refresh")}
                title={t("context.refresh")}
                aria-busy={isBusy}
                disabled={isBusy}
                onClick={renew}
              >
                {isBusy ? <StatusIcon status="running" /> : <RotateCw size={13} aria-hidden />}
              </button>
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
const NAMES = [110, 270, 240, 250, 150, 260, 230];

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
  system: "context.hint.system",
  instructions: "context.hint.instructions",
  summary: "context.hint.summary",
  messages: "context.hint.messages",
  remarks: "context.hint.remarks",
  "past-summaries": "context.hint.past-summaries",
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
  if (part.parts.length) {
    return (
      <Disclosure className="context-head" head={head}>
        <div className="context-group">
          {part.parts.map((inner) => (
            <Part key={inner.kind} part={inner} largest={largest} {...shown} />
          ))}
        </div>
      </Disclosure>
    );
  }
  if (!part.entries.length) return <div className="context-head">{head}</div>;
  // いくつもあるものは、見出しだけを並べる。
  const isListed = part.count > 1 || ["remarks", "past-summaries"].includes(part.kind);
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
      {open && <div className="context-body">{children}</div>}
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
