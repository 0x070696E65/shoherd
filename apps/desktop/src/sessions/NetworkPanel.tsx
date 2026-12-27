import {
  Activity,
  ChevronDown,
  Globe,
  Plug,
  Sparkle,
  SquareTerminal,
  type LucideIcon,
} from "lucide-react";
import { Fragment, memo, useState } from "react";
import { api, type NetworkKind, type NetworkReading, type NetworkRow } from "../api";
import { Bone } from "../common/Bone";
import { describeError } from "../common/errors";
import { formatSize } from "../common/format";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { DetailFoot } from "./DetailFoot";
import { describe, formatClock, formatSeconds } from "./network";
import { NetworkDetail } from "./NetworkDetail";
import type { DetailProps } from "./SessionDetail";
import { StatusIcon } from "./StatusIcon";
import { useReading } from "./useReading";

const KINDS = ["model", "mcp", "web", "command", "other"] as const satisfies NetworkKind[];

const ICONS: Record<NetworkKind, LucideIcon> = {
  model: Sparkle,
  mcp: Plug,
  web: Globe,
  command: SquareTerminal,
  other: Activity,
};

/** 一度に並べる行数。長い会話では数千行になる。 */
const PAGE = 200;

/** セッションの、外との通信。1往復を1行にして、新しい順に並べる。 */
export function NetworkPanel({ session, takenAt, range, paused, onOpen }: DetailProps) {
  const t = useT();
  const toast = useToast();
  const [kind, setKind] = useState<NetworkKind | null>(null);
  const [limit, setLimit] = useState(PAGE);
  const { data, error, isBusy, renew } = useReading(
    ["network", session.id, kind, limit],
    paused,
    (seen) => api.network(session.id, kind, limit, seen),
  );
  const reading = error ? undefined : data;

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
    : reading && t("network.total", { count: reading.total, range });
  return (
    <>
      {reading && (
        <>
          <p className="network-sum">
            <span title={t("network.sent")}>↑ {formatSize(reading.sent)}</span>
            <span title={t("network.received")}>↓ {formatSize(reading.received)}</span>
          </p>
          <Kinds
            counts={reading.counts}
            kind={kind}
            onChange={(next) => {
              setKind(next);
              setLimit(PAGE);
            }}
          />
          <Rows rows={reading.rows} takenAt={takenAt} />
          {reading.rows.length < reading.total && (
            <button
              type="button"
              className="network-more"
              onClick={() => setLimit(reading.rows.length + PAGE)}
            >
              {t("network.more")}
            </button>
          )}
        </>
      )}
      <DetailFoot note={note} isBusy={isBusy} onRenew={renew} onOpen={() => onOpen(session)}>
        {reading && (
          <button type="button" className="btn" disabled={reading.total === 0} onClick={save}>
            {t("network.export")}
          </button>
        )}
      </DetailFoot>
    </>
  );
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

function Rows({ rows, takenAt }: { rows: NetworkRow[]; takenAt: number }) {
  const t = useT();
  if (!rows.length) return <p className="network-empty">{t("network.empty")}</p>;
  const day = (at: number) =>
    new Date(at).toLocaleDateString(t.language, { month: "long", day: "numeric" });
  return (
    <div className="network-rows">
      <div className="network-line network-head" aria-hidden>
        <span />
        <span>{t("network.at")}</span>
        <span>{t("network.host")}</span>
        <span>{t("network.what")}</span>
        <span>{t("network.sent")}</span>
        <span>{t("network.received")}</span>
        <span>{t("network.duration")}</span>
      </div>
      {rows.map((row, index) => (
        <Fragment key={row.id}>
          {dayOf(row.at) !== dayOf(rows[index - 1]?.at ?? takenAt) && (
            <p className="network-break">{day(row.at)}</p>
          )}
          <Row row={row} now={row.live ? takenAt : 0} />
          {row.measuredFrom !== null && (
            <p className="network-break">
              {t("network.measuredFrom", { time: formatClock(row.measuredFrom).slice(0, 5) })}
            </p>
          )}
        </Fragment>
      ))}
    </div>
  );
}

/** `now` は、続いている通信の長さを出すときだけ使う。 */
const Row = memo(function Row({ row, now }: { row: NetworkRow; now: number }) {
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
            {text}
            {note && <small>{note}</small>}
          </span>
          {measured && measured.trips > 1 && row.action.kind === "other" && (
            <i>×{measured.trips}</i>
          )}
          {measured?.shared && <i title={t("network.sharedNote")}>{t("network.shared")}</i>}
        </span>
        <span>{measured ? formatSize(measured.sent) : "—"}</span>
        <span>{measured ? formatSize(measured.received) : "—"}</span>
        <span>{duration === null ? "—" : formatSeconds(duration, t)}</span>
      </button>
      {open && <NetworkDetail row={row} />}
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
