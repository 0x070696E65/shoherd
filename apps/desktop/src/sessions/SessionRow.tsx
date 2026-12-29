import { ChevronDown, EyeOff, Folder } from "lucide-react";
import { memo, type MouseEvent } from "react";
import type { Session } from "../api";
import { useNow } from "../common/clock";
import { Divided } from "../common/Divided";
import {
  formatCpu,
  formatDuration,
  formatMemory,
  formatTime,
  plain,
  present,
} from "../common/format";
import { useT } from "../common/i18n";
import { ToolIcon } from "../common/ToolIcon";
import { Metric } from "./Metric";
import { StatusIcon } from "./StatusIcon";
import { currentUsage, limitTitle, momentOf, placeName, rowSummary, sourceName } from "./text";
import { isProcessing, isWarning } from "./view";

export interface RowActions {
  open: (session: Session) => void;
  /** コンテキストを開閉する */
  expand: (id: string) => void;
  toggle: (id: string) => void;
  showMenu: (session: Session, event: MouseEvent, fromButton: boolean) => void;
  showWorkspaceMenu: (session: Session, button: HTMLElement) => void;
}

interface Props {
  session: Session;
  takenAt: number;
  /** 開いているアプリか、使っているツールのアイコン。なければ頭文字を出す */
  icon: string | undefined;
  /** ツールの名前も書くか */
  named: boolean;
  /** 衝突している相手の作業名を並べたもの */
  peers: string;
  expanded: boolean;
  selecting: boolean;
  selected: boolean;
  lifted: boolean;
  /** 監視を止めている間は、経過時間も一覧を作った時点で止める */
  paused: boolean;
  cpuWarning: number;
  gpuWarning: number;
  memoryWarning: number;
  actions: RowActions;
}

function stateClass(session: Session): string {
  if (session.excluded) return "excluded";
  return isWarning(session) ? "warn" : session.status;
}

const isUnchanged = (last: Props, next: Props) =>
  momentOf(last.session, last.takenAt, last.paused) ===
    momentOf(next.session, next.takenAt, next.paused) &&
  (Object.keys(next) as (keyof Props)[]).every(
    (key) => key === "takenAt" || last[key] === next[key],
  );

/** 一覧は2秒ごとに届く。変わった行だけを描き直す。 */
export const SessionRow = memo(function SessionRow(props: Props) {
  const { session, takenAt, peers, expanded, selecting, selected, lifted, actions } = props;
  const t = useT();
  const title = session.title ?? t("session.untitled");
  const summary = rowSummary(session, takenAt, t);
  const classes = ["session-item", stateClass(session)];
  if (expanded) classes.push("expanded");
  if (selected) classes.push("selected");
  if (lifted) classes.push("lifted");
  if (session.color) classes.push("marked", session.color);

  const activate = (event: MouseEvent<HTMLElement>) => {
    if (selecting) {
      actions.toggle(session.id);
      return;
    }
    // 文字を選択し終えて離したときは、何も開かない。
    const selection = getSelection();
    const isSelectingText =
      selection && !selection.isCollapsed && event.currentTarget.contains(selection.anchorNode);
    if (isSelectingText) return;
    const isOnText = (event.target as Element).closest(".session-title, .summary");
    if (isOnText) actions.open(session);
    else actions.expand(session.id);
  };
  const openSource = (event: MouseEvent) => {
    event.stopPropagation();
    actions.open(session);
  };
  const openLabel = t("row.open", { title, tool: sourceName(session) });

  return (
    // キーボードでは、右端の矢印で開閉する。
    <div className={classes.join(" ")} data-id={session.id} onClick={activate}>
      <div
        className="session-row"
        onContextMenu={(event) => {
          event.preventDefault();
          if (!selecting) actions.showMenu(session, event, false);
        }}
      >
        {selecting && (
          <input
            className="select-box"
            type="checkbox"
            tabIndex={-1}
            aria-hidden
            readOnly
            checked={selected}
          />
        )}
        <button
          type="button"
          className="session-more"
          aria-label={t("row.actions", { title })}
          aria-haspopup="dialog"
          onClick={(event) => {
            event.stopPropagation();
            actions.showMenu(session, event, true);
          }}
        >
          ⋯
        </button>
        <Source {...props} label={openLabel} onOpen={openSource} />
        <div className="work">
          {/* button 要素の中の文字は、WebKit では選択できない。押すと行のクリックになる。 */}
          <span
            role="button"
            tabIndex={0}
            className="session-title"
            aria-pressed={selecting ? selected : undefined}
            aria-label={selecting ? t("row.select", { title }) : openLabel}
            onKeyDown={(event) => {
              if (event.key !== "Enter" && event.key !== " ") return;
              event.preventDefault();
              if (!event.repeat) event.currentTarget.click();
            }}
          >
            {title}
          </span>
          <div className="session-line">
            <Workspace {...props} label={openLabel} onOpen={openSource} />
            {props.named && <span className="source-name">{sourceName(session)}</span>}
            <Delegated session={session} />
            {session.conflicts.length > 0 && (
              <span
                className="conflict-note"
                title={plain(present([session.worktree, session.id, ...session.conflicts]))}
              >
                <span className="kind">{t("status.conflict")}</span>{" "}
                <span>{t("row.conflict", { peers })}</span>
              </span>
            )}
            {summary.length > 0 && (
              <span className="summary" title={plain(summary)}>
                <Divided items={summary} oneLine />
              </span>
            )}
          </div>
        </div>
        <div className="progress">
          <State session={session} />
          <time title={t("row.updatedNote")} dateTime={new Date(session.lastIo).toISOString()}>
            {formatTime(session.lastIo, takenAt, t.language)}
          </time>
        </div>
        <Resource {...props} />
        <div className="metrics">
          <Duration session={session} takenAt={takenAt} paused={props.paused} />
          <small title={t("row.tokensNote")}>
            <UsageGauge session={session} takenAt={takenAt} />
            {session.contextTokens !== null && t("row.tokens", { count: session.contextTokens })}
          </small>
        </div>
        <button
          type="button"
          className="session-chevron"
          aria-label={t("detail.show", { title })}
          aria-expanded={expanded}
          onClick={(event) => {
            event.stopPropagation();
            actions.expand(session.id);
          }}
        >
          <ChevronDown size={14} aria-hidden />
        </button>
      </div>
    </div>
  );
}, isUnchanged);

interface SourceProps extends Props {
  label: string;
  onOpen: (event: MouseEvent) => void;
}

/** フォルダのアイコンは作業フォルダのメニューを、名前は元のツールを開く。 */
function Workspace({ session, selecting, actions, label, onOpen }: SourceProps) {
  const t = useT();
  const name = placeName(session, t);
  const path = session.cwd ?? undefined;
  return (
    <span className="ws-wrap">
      <button
        type="button"
        className="ws-folder"
        aria-label={t("disk.openLabel", { path: name })}
        aria-haspopup="dialog"
        title={path}
        disabled={selecting || !path}
        onClick={(event) => {
          event.stopPropagation();
          actions.showWorkspaceMenu(session, event.currentTarget);
        }}
      >
        <Folder size={14} aria-hidden />
      </button>
      <button
        type="button"
        className={session.project ? "ws-tag" : "ws-tag missing"}
        aria-label={`${name}, ${label}`}
        title={path}
        disabled={selecting}
        onClick={onOpen}
      >
        {name}
      </button>
    </span>
  );
}

function Source({ session, icon, selecting, label, onOpen }: SourceProps) {
  const t = useT();
  const source = sourceName(session);
  return (
    <button
      type="button"
      className="source-open"
      aria-label={label}
      title={t("menu.openIn", { app: source })}
      disabled={selecting}
      onClick={onOpen}
    >
      <ToolIcon name={source} icon={icon} />
    </button>
  );
}

/** これより多い作業は、割合だけを示す。 */
const MAX_STEPS = 6;

/** 委譲した作業のうち、終わったもの。 */
function Delegated({ session }: { session: Session }) {
  const t = useT();
  const { childrenDone: done = 0, childrenTotal: total = 0 } = session.delegation ?? {};
  if (!total) return null;
  const steps = Math.min(total, MAX_STEPS);
  const filled = Math.floor((done / total) * steps);
  const label = t("summary.children", { done, total });
  return (
    <span className="delegated" title={label} role="img" aria-label={label}>
      {Array.from({ length: steps }, (_, order) => (
        <i key={order} className={order < filled ? "done" : undefined} />
      ))}
      {done}/{total}
    </span>
  );
}

/** 監視していないセッションでは、今の状態の代わりに、監視していないことを示す。 */
function State({ session }: { session: Session }) {
  const t = useT();
  if (session.excluded) {
    return (
      <span className="state">
        {t("status.excluded")}
        <EyeOff size={15} aria-hidden />
      </span>
    );
  }
  return (
    <span className="state">
      {t(`status.${session.status}`)}
      <StatusIcon status={session.status} />
      {session.unread && <span className="unread" role="img" aria-label={t("row.unread")} />}
    </span>
  );
}

interface DurationProps {
  session: Session;
  takenAt: number;
  paused: boolean;
}

function Duration({ session, takenAt, paused }: DurationProps) {
  const t = useT();
  const startedAt = isProcessing(session) ? session.turnStartedAt : null;
  const ticking = startedAt !== null && !paused;
  const now = useNow(ticking);

  const until = ticking ? Math.max(now, takenAt) : takenAt;
  const duration = startedAt === null ? session.lastDuration : until - startedAt;
  if (duration === null || (isProcessing(session) && startedAt === null)) return <div>&nbsp;</div>;
  const running = startedAt !== null;
  return (
    <div title={t(running ? "row.elapsedNote" : "row.previousNote")}>
      <span className="duration-label">{t(running ? "row.elapsed" : "row.previous")}</span>
      <span className="duration">{formatDuration(duration)}</span>
    </div>
  );
}

/** プランの利用上限。いちばん使っている枠が先に上限に達するので、その枠を表す。 */
function UsageGauge({ session, takenAt }: { session: Session; takenAt: number }) {
  const t = useT();
  const windows = currentUsage(session, takenAt);
  if (!windows.length) return null;
  const used = Math.max(...windows.map((one) => one.usedPercent));
  const level = used >= 95 ? " full" : used >= 80 ? " high" : "";
  const length = 2 * Math.PI * 5;
  const filled = (length * Math.min(100, used)) / 100;
  const title = limitTitle({ ...session, usage: windows }, takenAt, t);
  return (
    <span className={`usage${level}`} title={title} role="img" aria-label={title}>
      <svg width="13" height="13" viewBox="0 0 13 13" aria-hidden>
        <g fill="none" stroke="currentColor" strokeWidth="2">
          <circle cx="6.5" cy="6.5" r="5" strokeOpacity=".25" />
          <circle
            cx="6.5"
            cy="6.5"
            r="5"
            strokeLinecap="round"
            strokeDasharray={`${filled} ${length}`}
            transform="rotate(-90 6.5 6.5)"
          />
        </g>
      </svg>
      {Math.round(used)}%
    </span>
  );
}

function Resource({ session, cpuWarning, gpuWarning, memoryWarning }: Props) {
  const t = useT();
  const { cpu, gpu, memory, state } = session.process;
  if (cpu === null || memory === null) {
    const ended = state === "ended";
    return (
      <div className="resource none" title={t(ended ? "block.ended" : "usage.unknownNote")}>
        {t(ended ? "usage.ended" : "usage.unknown")}
      </div>
    );
  }
  const shared = state === "shared" ? t("usage.sharedNote") : undefined;
  // 共有のプロセスの値はアプリ全体のもので、1つのセッションの基準とは比べられない。
  const high = !shared && (cpu >= cpuWarning || gpu >= gpuWarning || memory >= memoryWarning);
  // 使うセッションは少ないので、使っているときだけ間に挟む。
  const usesGpu = gpu >= 1;
  return (
    <div className={["resource", high && "high", usesGpu && "three"].filter(Boolean).join(" ")}>
      <Metric
        kind="cpu"
        isNamed
        value={formatCpu(cpu)}
        tip={t("usage.rowCpu")}
        note={shared ?? t("usage.rowCpuNote")}
      />
      {usesGpu && (
        <Metric
          kind="gpu"
          isNamed
          value={formatCpu(gpu)}
          tip={t("usage.rowGpu")}
          note={shared ?? t("usage.rowGpuNote")}
        />
      )}
      <Metric
        kind="memory"
        isNamed
        value={formatMemory(memory)}
        tip={t("usage.rowMemory")}
        note={shared ?? t("usage.rowMemoryNote")}
      />
    </div>
  );
}
