import {
  Activity,
  ChevronDown,
  Globe,
  Plug,
  Sparkle,
  SquareTerminal,
  type LucideIcon,
} from "lucide-react";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Fragment, memo, useRef, useState } from "react";
import {
  api,
  type NetworkKind,
  type NetworkPlace,
  type NetworkReading,
  type NetworkRow,
} from "../api";
import { Bone } from "../common/Bone";
import { Divided } from "../common/Divided";
import { describeError } from "../common/errors";
import { formatSize } from "../common/format";
import { useT } from "../common/i18n";
import { Tip } from "../common/Tip";
import { useToast } from "../common/toast";
import { DetailFoot } from "./DetailFoot";
import { describe, formatClock, formatSeconds, SIDES } from "./network";
import { NetworkContents } from "./NetworkContents";
import { NetworkDetail } from "./NetworkDetail";
import type { DetailProps } from "./SessionDetail";
import { StatusIcon } from "./StatusIcon";
import { KEEP_MS, restAfter, useReading } from "./useReading";

const KINDS = ["model", "mcp", "web", "command", "other"] as const satisfies NetworkKind[];

const ICONS: Record<NetworkKind, LucideIcon> = {
  model: Sparkle,
  mcp: Plug,
  web: Globe,
  command: SquareTerminal,
  other: Activity,
};

/** 終わりがこれだけ近づいたら、続きを読む（px）。 */
const AHEAD = 400;

/** `until` の行までを頼んで読んだもの。 */
interface Head extends NetworkReading {
  until: string | undefined;
}

/** セッションの、外との通信。1往復を1行にして、新しい順に並べる。 */
export function NetworkPanel({ session, takenAt, range, paused, onOpen }: DetailProps) {
  const t = useT();
  const toast = useToast();
  const [kind, setKind] = useState<NetworkKind | null>(null);
  // 古い分を読み足した後は、この行までを新しい分として読み直す。
  const [until, setUntil] = useState<NetworkPlace | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const older = useOlder(session.id, kind, until, paused);
  const { data, error, isBusy, renew } = useReading<Head>(
    ["network", session.id, kind],
    paused,
    async (last) => {
      const seen = last?.until === until?.id ? last?.mark : undefined;
      const next = await api.network(session.id, kind, until ? { until } : "latest", seen);
      return next && { ...next, until: until?.id };
    },
  );
  const reading = error ? undefined : data;
  const parts = reading ? [reading, ...older.parts] : [];
  const more = until ? older.more : reading?.more;

  const save = async () => {
    try {
      if (await api.exportNetwork(session.id)) toast(t("network.exported"));
    } catch (reason) {
      toast(t("network.exportFailed", { reason: describeError(reason, t) }));
    }
  };

  if (!data && !error) return <RowsSkeleton />;
  const note = error
    ? t("detail.failed", { reason: describeError(error, t) })
    : reading && <Divided items={[t("network.total", { count: reading.total }), range]} />;
  return (
    <>
      {reading && (
        <>
          {reading.sent + reading.received > 0 && (
            <p className="network-sum">
              <span title={t("network.sent")}>↑ {formatSize(reading.sent)}</span>
              <span title={t("network.received")}>↓ {formatSize(reading.received)}</span>
            </p>
          )}
          <Kinds
            counts={reading.counts}
            kind={kind}
            onChange={(next) => {
              setUntil(null);
              setKind(next);
              list.current?.scrollTo(0, 0);
            }}
          />
          {reading.rows.length > 0 ? (
            <div ref={list} className="network-list">
              <Heads />
              {parts.map(({ rows }, index) => (
                <Rows
                  key={index === 0 ? "latest" : rows[0]?.id}
                  session={session.id}
                  rows={rows}
                  above={dayOf(parts[index - 1]?.rows.at(-1)?.at ?? takenAt)}
                  now={rows.some((row) => row.live) ? takenAt : 0}
                />
              ))}
              {more && (
                <End
                  key={parts.length}
                  onReach={() => (until ? older.next() : setUntil(placeOf(reading.rows)))}
                />
              )}
            </div>
          ) : (
            <p className="network-empty">{t("network.empty")}</p>
          )}
        </>
      )}
      <DetailFoot
        note={note}
        isBusy={isBusy}
        onRenew={() => Promise.all([renew(), older.renew()])}
        onOpen={() => onOpen(session)}
      >
        {reading && (
          <button type="button" className="btn" disabled={reading.total === 0} onClick={save}>
            {t("network.export")}
          </button>
        )}
      </DetailFoot>
    </>
  );
}

const placeOf = (rows: NetworkRow[]): NetworkPlace | null => {
  const last = rows.at(-1);
  return last ? { at: last.at, id: last.id } : null;
};

/** `from` より古い行。続きを頼まれるたびに読み足し、終わった通信は読み直さない。 */
function useOlder(
  id: string,
  kind: NetworkKind | null,
  from: NetworkPlace | null,
  paused: boolean,
) {
  const older = useInfiniteQuery({
    queryKey: ["network", id, kind, from],
    enabled: from !== null,
    staleTime: Infinity,
    gcTime: KEEP_MS,
    initialPageParam: from,
    queryFn: async ({ pageParam }) => {
      const startedAt = performance.now();
      const { rows, more } = (await api.network(id, kind, { before: pageParam! }))!;
      return { rows, more, took: performance.now() - startedAt };
    },
    getNextPageParam: ({ rows, more }) => (more ? placeOf(rows) : null),
    refetchInterval: ({ state }) => {
      const pages = state.data?.pages ?? [];
      const isLive = pages.some(({ rows }) => rows.some((row) => row.live));
      return !paused && isLive && restAfter(pages.reduce((sum, { took }) => sum + took, 0));
    },
  });
  return {
    parts: older.data?.pages ?? [],
    // 読めなかったときは、更新を押すまで読み直さない。
    more: older.hasNextPage && !older.isFetching && !older.isError,
    next: older.fetchNextPage,
    renew: async () => {
      if (from) await older.refetch();
    },
  };
}

/** 一覧の終わり。見える所まで近づくと `onReach` を1度呼ぶ。 */
function End({ onReach }: { onReach: () => void }) {
  const watch = (end: HTMLDivElement) => {
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        observer.disconnect();
        onReach();
      },
      { root: end.closest(".network-list"), rootMargin: `${AHEAD}px` },
    );
    observer.observe(end);
    return () => observer.disconnect();
  };
  return <div ref={watch} />;
}

interface KindsProps {
  counts: NetworkReading["counts"];
  kind: NetworkKind | null;
  onChange: (kind: NetworkKind | null) => void;
}

function Kinds({ counts, kind, onChange }: KindsProps) {
  const t = useT();
  const all = Object.values(counts).reduce((sum, count) => sum + count, 0);
  return (
    <div className="network-kinds" role="group" aria-label={t("network.kinds")}>
      {[null, ...KINDS].map((value) => (
        <button
          key={value}
          type="button"
          aria-pressed={kind === value}
          onClick={() => onChange(value)}
        >
          {t(`network.kind.${value ?? "all"}`)}
          <span>{value ? (counts[value] ?? 0) : all}</span>
        </button>
      ))}
    </div>
  );
}

const dayOf = (at: number) => new Date(at).toDateString();

function Heads() {
  const t = useT();
  return (
    <div className="network-line network-head" aria-hidden>
      <span />
      <span>{t("network.at")}</span>
      <span>{t("network.host")}</span>
      <span>{t("network.what")}</span>
      <span>{t("network.sent")}</span>
      <span>{t("network.received")}</span>
      <span>{t("network.duration")}</span>
    </div>
  );
}

interface RowsProps {
  session: string;
  rows: NetworkRow[];
  /** すぐ上の行の日付 */
  above: string;
  /** 続いている通信があるときだけ渡す */
  now: number;
}

/** 続けて読んだ、ひとまとまりの行。 */
const Rows = memo(function Rows({ session, rows, above, now }: RowsProps) {
  const t = useT();
  const day = (at: number) =>
    new Date(at).toLocaleDateString(t.language, { month: "long", day: "numeric" });
  const days = rows.map((row) => dayOf(row.at));
  return (
    <div className="network-rows">
      {rows.map((row, index) => (
        <Fragment key={row.id}>
          {days[index] !== (days[index - 1] ?? above) && (
            <p className="network-break">{day(row.at)}</p>
          )}
          <Row session={session} row={row} now={row.live ? now : 0} />
          {row.measuredFrom !== null && (
            <p className="network-break">
              {t("network.measuredFrom", { time: formatClock(row.measuredFrom).slice(0, 5) })}
            </p>
          )}
        </Fragment>
      ))}
    </div>
  );
});

interface RowProps {
  session: string;
  row: NetworkRow;
  /** 続いている通信の長さを出すときだけ使う */
  now: number;
}

const Row = memo(function Row({ session, row, now }: RowProps) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const { measured, live, failed } = row;
  const { text, note } = describe(row.action, t);
  const Icon = ICONS[row.action.kind];
  // 応答を待っている間は、まだ長さがない。
  const duration =
    row.duration ?? (live ? Math.max(1, Math.round((now - row.at) / 1000)) * 1000 : null);
  const state = [live && "live", failed && "failed"].filter(Boolean).join(" ");
  return (
    <>
      <button
        type="button"
        className={`network-line ${state}`}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <ChevronDown size={14} aria-hidden />
        <time>{formatClock(row.at)}</time>
        <span title={row.host ?? undefined}>{row.host ?? "—"}</span>
        <span className="network-what">
          {live ? <StatusIcon status="running" /> : <Icon size={13} aria-hidden />}
          <span>
            <Divided items={text} oneLine />
            {note && note.length > 0 && (
              <small>
                <Divided items={note} oneLine />
              </small>
            )}
          </span>
          {measured && measured.trips > 1 && row.action.kind === "other" && (
            <i>×{measured.trips}</i>
          )}
          {measured?.shared && <i title={t("network.sharedNote")}>{t("network.shared")}</i>}
        </span>
        {SIDES.map((side) => {
          const size = measured && formatSize(measured[side]);
          return (
            <Tip
              key={side}
              title={[t(`network.${side}`), size].filter(Boolean).join(" ")}
              body={<NetworkContents session={session} row={row} side={side} max={5} />}
            >
              {size ?? "—"}
            </Tip>
          );
        })}
        <span>{duration === null ? "—" : formatSeconds(duration, t)}</span>
      </button>
      {open && <NetworkDetail session={session} row={row} />}
    </>
  );
});

/** 行ごとの、相手と内容の長さ（px）。揃いすぎないようにする。 */
const LENGTHS = [
  [104, 190],
  [104, 160],
  [72, 230],
  [104, 175],
  [96, 120],
  [104, 205],
];

/** 読んでいる間に、行と同じ場所へ出す形。 */
function RowsSkeleton() {
  const t = useT();
  return (
    <div className="network-rows skeleton" role="status" aria-label={t("network.loading")}>
      {LENGTHS.map(([host, what]) => (
        <div key={what} className="network-line">
          <Bone width="14px" />
          <Bone width="46px" />
          <Bone width={`${host}px`} />
          <Bone width={`min(${what}px, 100%)`} />
          <Bone width="40px" />
          <Bone width="40px" />
          <Bone width="28px" />
        </div>
      ))}
    </div>
  );
}
