import { ChevronDown, Folder, Lock, SquareArrowOutUpRight, Trash2 } from "lucide-react";
import { useCallback, useId, useState, type ReactNode } from "react";
import {
  api,
  type DiskEntry,
  type DiskKind,
  type DiskPart,
  type DiskPlace,
  type DiskReport,
  type DiskSource,
  type DiskView,
  type Info,
  type OpenWith,
} from "../api";
import { Divided } from "../common/Divided";
import { describeError } from "../common/errors";
import { formatSize, formatTime, plain, present, shortenHome, type Text } from "../common/format";
import { Group } from "../common/Group";
import { useT, type Key } from "../common/i18n";
import { Menu, MenuItem, type Anchor } from "../common/Menu";
import { oneOf, useStored } from "../common/stored";
import { useToast } from "../common/toast";
import { ToolIcon } from "../common/ToolIcon";
import { CleanupDialog } from "./CleanupDialog";
import { Skeleton, TotalSkeleton } from "./Skeleton";
import {
  cleanupNote,
  cleanupTarget,
  entryName,
  entryNote,
  isToolData,
  sourceIcon,
  SOURCE_NAMES,
  sourcesOf,
  type Cleanup,
} from "./text";
import { REFRESH_MINUTES, useDiskReport } from "./useDiskReport";

/** 一度に並べる行数。作ったフォルダは数百件になることがある。 */
const MAX_ROWS = 200;
/** 作ったフォルダは、初めはこれだけ見せる。その下にある、大きなデータに気付けるようにする。 */
const FIRST_ROWS = 5;

const TITLES = {
  storage: "disk.storageTitle",
  memory: "nav.memory",
  history: "nav.history",
} satisfies Record<DiskView, Key>;

type Open = Cleanup & { anchor?: Anchor };

export function DiskPanel({ view, info }: { view: DiskView; info: Info }) {
  const t = useT();
  const toast = useToast();
  const [source, setSource] = useState<DiskSource | "">("");
  const [showAll, setShowAll] = useState(false);
  const [open, setOpen] = useState<Open>();
  const showError = (error: unknown) =>
    toast(t("open.failed", { reason: describeError(error, t) }));
  const { report, measuring, loading, renewing, reload, measure } = useDiskReport(view, (error) =>
    toast(describeError(error, t)),
  );
  const { home } = info;
  const shorten = useCallback((path: string) => shortenHome(path, home), [home]);

  const all = report?.entries ?? [];
  const sources = sourcesOf(view, all);
  // 再計測で選んだツールのデータがなくなったら、すべてを見せる。
  const chosenSource = source && sources.includes(source) ? source : "";
  const entries = all.filter((entry) => !chosenSource || entry.source === chosenSource);
  const total = sum(entries);
  const now = report?.measuredAt ?? Date.now();

  const openWith = (entry: DiskEntry, target: OpenWith, place: DiskPlace) =>
    api.openDisk(view, entry.id, target, place).catch(showError);

  const created = entries.filter((entry) => !isToolData(entry));
  const managed = entries.filter(isToolData);
  const more = (list: DiskEntry[]) =>
    list.length > MAX_ROWS && <p>{t("disk.more", { count: list.length - MAX_ROWS })}</p>;
  const rows = (list: DiskEntry[]) =>
    list.map((entry) => (
      <DiskRow
        key={entry.id}
        entry={entry}
        icon={sourceIcon(entry.source, info)}
        name={entryName(entry, shorten, t)}
        note={entryNote(entry, now, shorten, t)}
        share={total ? (entry.bytes / total) * 100 : 0}
        now={now}
        shorten={shorten}
        readOnly={info.readOnly}
        onOpen={(place, target = "files") => openWith(entry, target, place)}
        onMenu={(button) => {
          const rect = button.getBoundingClientRect();
          const anchor = { x: rect.left, y: rect.bottom + 4, top: rect.top - 4 };
          setOpen({ entry, anchor });
        }}
        onCleanup={(part) =>
          info.readOnly ? toast(t("app.readOnlyNote")) : setOpen({ entry, part })
        }
        onLock={(reason) => toast(reason)}
      />
    ));

  return (
    <section
      className={renewing ? "panel disk-panel renewing" : "panel disk-panel"}
      aria-label={t(`nav.${view}`)}
      aria-busy={loading || renewing}
    >
      <header className="disk-head">
        <div className="disk-title">
          <h2>{t(TITLES[view])}</h2>
          <div className="disk-tools">
            {view !== "storage" && (
              <select
                aria-label={t("disk.agent")}
                value={chosenSource}
                onChange={(event) => setSource(event.target.value as DiskSource | "")}
              >
                <option value="">{t("disk.allAgents")}</option>
                {sources.map((value) => (
                  <option key={value} value={value}>
                    {SOURCE_NAMES[value]}
                  </option>
                ))}
              </select>
            )}
            <button type="button" className="btn" disabled={measuring} onClick={measure}>
              {t(measuring ? "disk.measuring" : "disk.measure")}
            </button>
          </div>
        </div>
        {loading && <TotalSkeleton />}
        {report?.measuredAt != null && (
          <Total view={view} report={report} total={total} count={entries.length} />
        )}
        {view === "storage" && sources.length > 0 && (
          <div className="disk-categories" role="group" aria-label={t("disk.agent")}>
            {(["", ...bySize(sources, all)] as const).map((value) => (
              <button
                key={value}
                type="button"
                aria-pressed={chosenSource === value}
                onClick={() => setSource(value)}
              >
                {value && <ToolIcon name={SOURCE_NAMES[value]} icon={sourceIcon(value, info)} />}
                {value ? SOURCE_NAMES[value] : t("disk.all")}{" "}
                <span>
                  {formatSize(sum(all.filter((entry) => !value || entry.source === value)))}
                </span>
              </button>
            ))}
          </div>
        )}
        <Progress measuring={measuring} scanning={report?.scanning} measuredAt={now} />
      </header>

      <div className="disk-list">
        {loading && <Skeleton />}
        {view === "storage"
          ? report?.measuredAt != null && (
              <>
                <Section name="created" entries={created}>
                  {created.length === 0 && <p>{t("disk.nothingCreated")}</p>}
                  {rows(created.slice(0, showAll ? MAX_ROWS : FIRST_ROWS))}
                  {!showAll && created.length > FIRST_ROWS && (
                    <button type="button" className="disk-all" onClick={() => setShowAll(true)}>
                      {t("disk.showAll", { count: created.length - FIRST_ROWS })}
                    </button>
                  )}
                  {showAll && more(created)}
                </Section>
                <Section name="managed" entries={managed}>
                  {managed.length === 0 && <p>{t("disk.empty")}</p>}
                  {rows(managed)}
                </Section>
              </>
            )
          : report?.measuredAt != null && (
              <div className="surface">
                <div className="disk-rows">
                  {entries.length === 0 && <p>{t("disk.empty")}</p>}
                  {rows(entries.slice(0, MAX_ROWS))}
                  {more(entries)}
                </div>
              </div>
            )}
      </div>

      {open?.anchor && (
        <OpenMenu
          entry={open.entry}
          name={entryName(open.entry, shorten, t)}
          anchor={open.anchor}
          fileManager={info.platform === "macos" ? "Finder" : t("menu.fileManager")}
          onOpen={(target, place) => openWith(open.entry, target, place)}
          onClose={() => setOpen(undefined)}
        />
      )}
      {open && !open.anchor && (
        <CleanupDialog
          prepare={() => api.planCleanup(view, open.entry.id, open.part?.name)}
          target={(plan) => cleanupTarget(open, plan?.count, shorten, t)}
          mono
          note={cleanupNote(open, t)}
          onClose={() => setOpen(undefined)}
          onDone={() => reload().catch(showError)}
        />
      )}
    </section>
  );
}

const sum = (entries: DiskEntry[]) => entries.reduce((total, entry) => total + entry.bytes, 0);

function bySize(sources: DiskSource[], entries: DiskEntry[]): DiskSource[] {
  const size = (source: DiskSource) => sum(entries.filter((entry) => entry.source === source));
  return [...sources].sort((a, b) => size(b) - size(a));
}

interface OpenMenuProps {
  entry: DiskEntry;
  name: string;
  anchor: Anchor;
  fileManager: string;
  onOpen: (target: OpenWith, place: DiskPlace) => void;
  onClose: () => void;
}

function OpenMenu({ entry, name, anchor, fileManager, onOpen, onClose }: OpenMenuProps) {
  const t = useT();
  return (
    <Menu label={t("disk.openLabel", { path: name })} anchor={anchor} onClose={onClose}>
      <MenuItem onSelect={() => onOpen("files", "shown")}>
        {t("menu.files", { app: fileManager })}
      </MenuItem>
      <MenuItem onSelect={() => onOpen("terminal", "shown")}>{t("menu.terminal")}</MenuItem>
      {["memory", "history"].includes(entry.kind) && entry.path && (
        <>
          <hr />
          <MenuItem onSelect={() => onOpen("files", "storage")}>{t("disk.openStorage")}</MenuItem>
        </>
      )}
    </Menu>
  );
}

interface TotalProps {
  view: DiskView;
  report: DiskReport;
  total: number;
  count: number;
}

function Total({ view, report, total, count }: TotalProps) {
  const t = useT();
  const { free, total: capacity } = report;
  const parts = present([
    view !== "storage" && t("disk.directories", { count }),
    t("disk.order"),
    free !== null &&
      capacity !== null &&
      t("disk.space", { free: formatSize(free), total: formatSize(capacity) }),
  ]);
  return (
    <div>
      <strong className="disk-total">{formatSize(total)}</strong>{" "}
      <small>
        <Divided items={parts} />
      </small>
    </div>
  );
}

interface ProgressProps {
  measuring: boolean;
  scanning: DiskReport["scanning"] | undefined;
  measuredAt: number;
}

function Progress({ measuring, scanning, measuredAt }: ProgressProps) {
  const t = useT();
  const text = (): Text => {
    // 始めた直後は、まだ全部の件数が分からない。
    if (measuring && scanning?.done) {
      return t("disk.measuringCount", { done: scanning.done, total: scanning.total });
    }
    if (measuring) return t("disk.measuring");
    const time = formatTime(measuredAt, Date.now(), t.language);
    return [t("disk.measuredAt", { time }), t("disk.refreshes", { minutes: REFRESH_MINUTES })];
  };
  return (
    <p className="disk-progress" role="status">
      <Divided items={text()} />
    </p>
  );
}

interface SectionProps {
  name: "created" | "managed";
  entries: DiskEntry[];
  children: ReactNode;
}

function Section({ name, entries, children }: SectionProps) {
  const t = useT();
  const [state, setState] = useStored(`storage.${name}`, "open", isSectionState);
  const isOpen = state === "open";
  return (
    <section aria-label={t(`disk.${name}`)}>
      <Group
        label={t(`disk.${name}`)}
        count={
          <Divided items={[t("disk.items", { count: entries.length }), formatSize(sum(entries))]} />
        }
        open={isOpen}
        onToggle={() => setState(isOpen ? "closed" : "open")}
      >
        <div className="disk-rows">{children}</div>
      </Group>
    </section>
  );
}

const isSectionState = oneOf(["open", "closed"]);

interface RowProps {
  entry: DiskEntry;
  icon: string | undefined;
  name: string;
  note: string[];
  share: number;
  now: number;
  shorten: (path: string) => string;
  readOnly: boolean;
  onOpen: (place: DiskPlace, target?: OpenWith) => void;
  onMenu: (button: HTMLElement) => void;
  /** `part` があれば、その会話だけを移す */
  onCleanup: (part?: DiskPart) => void;
  onLock: (reason: string) => void;
}

function DiskRow(props: RowProps) {
  const t = useT();
  const { entry, icon, name, note, share, readOnly, onOpen } = props;
  const [isOpen, setIsOpen] = useState(false);
  const detailsId = useId();
  const hasDetails = entry.parts.length > 0;
  const detailsLabel = t(DETAILS[entry.kind] ?? "disk.whatIsThis");
  return (
    <div
      className="disk-row"
      data-entry={entry.id}
      onClick={(event) => {
        const target = event.target as Element;
        if (target.closest(".disk-icon, .disk-details") || isSelecting()) return;
        // パスは開き、ほかの場所は内訳を開閉する。
        if (hasDetails && !target.closest(".disk-path")) setIsOpen(!isOpen);
        else onOpen("shown");
      }}
    >
      <ToolIcon name={SOURCE_NAMES[entry.source]} icon={icon} />
      <div className="disk-body">
        <div className="disk-name">
          <button
            type="button"
            className="disk-icon disk-folder"
            aria-label={t("disk.openLabel", { path: name })}
            aria-haspopup="dialog"
            onClick={(event) => props.onMenu(event.currentTarget)}
          >
            <Folder size={14} aria-hidden />
          </button>
          <button type="button" className="disk-path">
            {isToolData(entry) ? (
              <>
                <strong>{SOURCE_NAMES[entry.source]}</strong>{" "}
                <span className="kind">{t(`disk.kind.${entry.kind}`)}</span>
              </>
            ) : (
              <code>{name}</code>
            )}
          </button>
        </div>
        <small title={plain(note)}>
          <Divided items={note} oneLine />
        </small>
      </div>
      <div className="disk-track" aria-hidden>
        <i style={{ width: `${share}%` }} />
      </div>
      <div className="disk-size">
        <b>{formatSize(entry.bytes)}</b>
        <span>{share < 0.1 ? t("disk.tiny") : `${share.toFixed(1)}%`}</span>
      </div>
      {entry.lock ? (
        <button
          type="button"
          className="disk-icon disk-lock"
          aria-label={t(`disk.lock.${entry.lock}`)}
          title={t(`disk.lock.${entry.lock}`)}
          onClick={() => props.onLock(t(`disk.lock.${entry.lock!}`))}
        >
          <Lock size={15} strokeWidth={1.7} aria-hidden />
        </button>
      ) : (
        <button
          type="button"
          className="disk-icon cleanup"
          aria-label={t("disk.cleanupLabel", { path: name })}
          title={t(readOnly ? "app.readOnlyNote" : "cleanup.confirm")}
          aria-disabled={readOnly}
          onClick={() => props.onCleanup()}
        >
          <Trash2 size={15} strokeWidth={1.8} aria-hidden />
        </button>
      )}
      {hasDetails && (
        <button
          type="button"
          className="disk-toggle"
          aria-label={detailsLabel}
          aria-expanded={isOpen}
          aria-controls={detailsId}
          title={detailsLabel}
        >
          <ChevronDown size={14} aria-hidden />
        </button>
      )}
      {isOpen && <Details {...props} id={detailsId} />}
    </div>
  );
}

function EditButton({ path, onOpen }: { path: string; onOpen: () => void }) {
  const t = useT();
  return (
    <button
      type="button"
      className="disk-icon disk-edit"
      aria-label={t("disk.editLabel", { path })}
      title={t("disk.edit")}
      onClick={onOpen}
    >
      <SquareArrowOutUpRight size={13} strokeWidth={1.8} aria-hidden />
    </button>
  );
}

/** 文字を選択し終えて離したときは、押したことにしない。 */
const isSelecting = () => Boolean(getSelection()?.toString());

type DetailsProps = Pick<
  RowProps,
  "entry" | "now" | "shorten" | "readOnly" | "onOpen" | "onCleanup"
>;

function Details({ id, ...props }: DetailsProps & { id: string }) {
  const { entry, now, shorten, readOnly, onOpen, onCleanup } = props;
  const t = useT();
  const rest = entry.count - entry.parts.length;
  return (
    <div id={id} className="disk-details">
      {helpKeys(entry).map((key) => (
        <p key={key}>{t(key)}</p>
      ))}
      <ul>
        {entry.parts.map((part) => (
          <li key={part.name}>
            <div className="disk-name">
              <button
                type="button"
                className="disk-path"
                onClick={() => !isSelecting() && onOpen({ part: part.name })}
              >
                {shorten(part.name)}
              </button>
              {part.editable && (
                <EditButton
                  path={shorten(part.name)}
                  onOpen={() => onOpen({ part: part.name }, "editor")}
                />
              )}
            </div>
            {part.modifiedAt !== null && (
              <time>{formatTime(part.modifiedAt, now, t.language)}</time>
            )}
            <span>{formatSize(part.bytes)}</span>
            {entry.kind === "history" && (
              <button
                type="button"
                className="disk-icon cleanup"
                aria-label={t("disk.cleanupLabel", { path: shorten(part.name) })}
                title={t(readOnly ? "app.readOnlyNote" : "cleanup.confirm")}
                aria-disabled={readOnly}
                onClick={() => onCleanup(part)}
              >
                <Trash2 size={14} strokeWidth={1.8} aria-hidden />
              </button>
            )}
          </li>
        ))}
        {rest > 0 && <li>{t("disk.partsMore", { count: rest })}</li>}
      </ul>
      {!isToolData(entry) && <p>{t("disk.location", { path: shorten(entry.location) })}</p>}
    </div>
  );
}

const DETAILS: Partial<Record<DiskKind, Key>> = {
  memory: "disk.memoryDetails",
  history: "disk.historyDetails",
};

/** 何のデータかと、減らし方。 */
function helpKeys(entry: DiskEntry): Key[] {
  if (isToolData(entry)) {
    const isClaudeApp = entry.source === "claude-desktop";
    return [
      `disk.about.${entry.kind}`,
      isClaudeApp ? "disk.reduce.claude-desktop" : "disk.reduce.other",
    ];
  }
  // Codex のメモリだけは、ほかのディレクトリにも関わる。
  return entry.kind === "memory" && entry.source === "codex" ? ["disk.codexMemoryHelp"] : [];
}
