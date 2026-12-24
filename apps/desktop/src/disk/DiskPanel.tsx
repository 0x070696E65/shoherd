import { File, Folder, Lock, Trash2 } from "lucide-react";
import { useCallback, useState } from "react";
import {
  api,
  type DiskEntry,
  type DiskKind,
  type DiskSource,
  type DiskView,
  type Info,
  type OpenWith,
} from "../api";
import { describeError } from "../common/errors";
import { formatSize, formatTime, shortenHome } from "../common/format";
import { useT, type Key } from "../common/i18n";
import { Menu, MenuItem, type Anchor } from "../common/Menu";
import { useToast } from "../common/toast";
import { CleanupDialog } from "./CleanupDialog";
import { entryName, entryNote, isFile, SOURCE_NAMES } from "./text";
import { REFRESH_MINUTES, useDiskReport } from "./useDiskReport";

/** 一度に並べる行数。作成したファイルは数百件になることがある。 */
const MAX_ROWS = 200;

const TITLES = {
  storage: "disk.storageTitle",
  memory: "nav.memory",
  history: "nav.history",
} satisfies Record<DiskView, Key>;

type Open = { entry: DiskEntry; anchor?: Anchor };

export function DiskPanel({ view, info }: { view: DiskView; info: Info }) {
  const t = useT();
  const toast = useToast();
  const [source, setSource] = useState<DiskSource | "">("");
  const [kind, setKind] = useState<DiskKind | "">("");
  const [open, setOpen] = useState<Open>();
  const showError = (error: unknown) =>
    toast(t("open.failed", { reason: describeError(error, t) }));
  const { report, measuring, reload, measure } = useDiskReport(view, (error) =>
    toast(describeError(error, t)),
  );
  const { home } = info;
  const shorten = useCallback((path: string) => shortenHome(path, home), [home]);

  const all = report?.entries ?? [];
  const sources = [...new Set(all.map((entry) => entry.source))];
  const kinds = [...new Set(all.map((entry) => entry.kind))].sort();
  // 再計測で選んだ種類がなくなったら、すべてを見せる。
  const chosenSource = source && sources.includes(source) ? source : "";
  const chosenKind = kind && kinds.includes(kind) ? kind : "";
  const inSource = all.filter((entry) => !chosenSource || entry.source === chosenSource);
  const entries = inSource.filter((entry) => !chosenKind || entry.kind === chosenKind);
  const total = sum(entries);
  const now = report?.measuredAt ?? Date.now();

  const openWith = (entry: DiskEntry, target: OpenWith) =>
    api.openDisk(view, entry.id, target).catch(showError);

  const unit = view === "storage" ? "disk.items" : "disk.directories";

  return (
    <section className="panel disk-panel" aria-label={t(`nav.${view}`)}>
      <div className="disk-head">
        <h2>{t(TITLES[view])}</h2>
        <div className="disk-tools">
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
          <button type="button" className="btn" disabled={measuring} onClick={measure}>
            {t(measuring ? "disk.measuring" : "disk.measure")}
          </button>
        </div>
      </div>

      {report?.measuredAt != null && (
        <div>
          <strong className="disk-total">{formatSize(total)}</strong>{" "}
          <small>
            {t(unit, { count: entries.length })} · {t("disk.order")}
            {report.free !== null && report.total !== null && (
              <>
                {" · "}
                {t("disk.space", {
                  free: formatSize(report.free),
                  total: formatSize(report.total),
                })}
              </>
            )}
          </small>
        </div>
      )}
      {view === "storage" && kinds.length > 0 && (
        <div className="disk-categories" role="group" aria-label={t("disk.kinds")}>
          {(["", ...kinds] as const).map((value) => {
            const size = sum(inSource.filter((entry) => !value || entry.kind === value));
            return (
              <button
                key={value}
                type="button"
                aria-pressed={chosenKind === value}
                onClick={() => setKind(value)}
              >
                {value ? t(`disk.kind.${value}`) : t("disk.all")} {formatSize(size)}
              </button>
            );
          })}
        </div>
      )}
      <p className="disk-progress" role="status">
        {measuring
          ? report?.scanning?.total
            ? t("disk.measuringLogs", {
                done: report.scanning.done,
                total: report.scanning.total,
              })
            : t("disk.measuring")
          : t("disk.measuredAt", {
              time: formatTime(now, Date.now(), t.language),
              minutes: REFRESH_MINUTES,
            })}
      </p>
      <div className="disk-about">
        <p>{t(`disk.${view}Note`)}</p>
        {view === "storage" && (
          <>
            <dl>
              {kinds
                .filter((value) => !chosenKind || value === chosenKind)
                .map((value) => (
                  <div key={value}>
                    <dt>{t(`disk.kind.${value}`)}</dt>
                    <dd>{t(`disk.about.${value as "sqlite"}`)}</dd>
                  </div>
                ))}
            </dl>
            <p>
              <Lock size={12} strokeWidth={1.8} aria-hidden /> {t("disk.lockNote")}
            </p>
          </>
        )}
      </div>

      <div className="disk-rows">
        {report?.measuredAt != null && entries.length === 0 && <p>{t("disk.empty")}</p>}
        {entries.slice(0, MAX_ROWS).map((entry) => (
          <DiskRow
            key={entry.id}
            entry={entry}
            name={entryName(entry, shorten, t)}
            note={entryNote(entry, now, t)}
            share={total ? (entry.bytes / total) * 100 : 0}
            location={shorten(entry.location)}
            readOnly={info.readOnly}
            onOpen={() => openWith(entry, "files")}
            onMenu={(button) => {
              const rect = button.getBoundingClientRect();
              const anchor = { x: rect.left, y: rect.bottom + 4, top: rect.top - 4 };
              setOpen({ entry, anchor });
            }}
            onCleanup={() => (info.readOnly ? toast(t("app.readOnlyNote")) : setOpen({ entry }))}
            onLock={(reason) => toast(reason)}
          />
        ))}
        {entries.length > MAX_ROWS && (
          <p>{t("disk.more", { count: entries.length - MAX_ROWS })}</p>
        )}
      </div>

      {open?.anchor && (
        <Menu
          label={t("disk.openLabel", { path: entryName(open.entry, shorten, t) })}
          anchor={open.anchor}
          onClose={() => setOpen(undefined)}
        >
          <MenuItem onSelect={() => openWith(open.entry, "files")}>
            {t(isFile(open.entry) ? "menu.reveal" : "menu.files", {
              app: info.platform === "macos" ? "Finder" : t("menu.fileManager"),
            })}
          </MenuItem>
          <MenuItem onSelect={() => openWith(open.entry, "terminal")}>
            {t(isFile(open.entry) ? "menu.parentTerminal" : "menu.terminal")}
          </MenuItem>
        </Menu>
      )}
      {open && !open.anchor && (
        <CleanupDialog
          view={view}
          entry={open.entry}
          shorten={shorten}
          onClose={() => setOpen(undefined)}
          onDone={() => reload().catch(showError)}
        />
      )}
    </section>
  );
}

const sum = (entries: DiskEntry[]) => entries.reduce((total, entry) => total + entry.bytes, 0);

interface RowProps {
  entry: DiskEntry;
  name: string;
  note: string;
  share: number;
  location: string;
  readOnly: boolean;
  onOpen: () => void;
  onMenu: (button: HTMLElement) => void;
  onCleanup: () => void;
  onLock: (reason: string) => void;
}

function DiskRow(props: RowProps) {
  const t = useT();
  const { entry, name, note, share, readOnly } = props;
  const Icon = isFile(entry) ? File : Folder;
  return (
    <div
      className="disk-row"
      data-entry={entry.id}
      onClick={(event) => {
        const isControl = (event.target as Element).closest(".disk-icon, details");
        if (!isControl && !getSelection()?.toString()) props.onOpen();
      }}
    >
      <button
        type="button"
        className="disk-icon"
        aria-label={t("disk.openLabel", { path: name })}
        aria-haspopup="dialog"
        onClick={(event) => props.onMenu(event.currentTarget)}
      >
        <Icon size={18} strokeWidth={1.7} aria-hidden />
      </button>
      <div className="disk-body">
        <button type="button" className="disk-path">
          <code>{name}</code>
        </button>
        <b>{formatSize(entry.bytes)}</b>
        <small>{note}</small>
        <span>{share < 0.1 ? t("disk.tiny") : `${share.toFixed(1)}%`}</span>
        <div className="disk-track" aria-hidden>
          <i style={{ width: `${share}%` }} />
        </div>
        {entry.parts.length > 0 && <Details entry={entry} location={props.location} />}
      </div>
      {entry.lock ? (
        <button
          type="button"
          className="disk-icon disk-lock"
          aria-label={t(`disk.lock.${entry.lock}`)}
          title={t(`disk.lock.${entry.lock}`)}
          onClick={() => props.onLock(t(`disk.lock.${entry.lock!}`))}
        >
          <Lock size={16} strokeWidth={1.7} aria-hidden />
        </button>
      ) : (
        <button
          type="button"
          className="disk-icon cleanup"
          aria-label={t("disk.cleanupLabel", { path: name })}
          title={t(readOnly ? "app.readOnlyNote" : "cleanup.confirm")}
          aria-disabled={readOnly}
          onClick={props.onCleanup}
        >
          <Trash2 size={17} strokeWidth={1.8} aria-hidden />
        </button>
      )}
    </div>
  );
}

function Details({ entry, location }: { entry: DiskEntry; location: string }) {
  const t = useT();
  const rest = entry.count - entry.parts.length;
  return (
    <details>
      <summary>{t(DETAILS[entry.kind] ?? "disk.sqliteDetails")}</summary>
      <ul>
        {entry.parts.map((part) => (
          <li key={part.name}>
            {part.name} <span>{formatSize(part.bytes)}</span>
          </li>
        ))}
        {rest > 0 && <li>{t("disk.partsMore", { count: rest })}</li>}
      </ul>
      <p>{t("disk.location", { path: location })}</p>
      <p>{t(helpKey(entry))}</p>
    </details>
  );
}

const DETAILS: Partial<Record<DiskKind, Key>> = {
  memory: "disk.memoryDetails",
  history: "disk.historyDetails",
};

function helpKey(entry: DiskEntry): Key {
  if (entry.kind === "memory") {
    return entry.source === "codex" ? "disk.codexMemoryHelp" : "disk.memoryHelp";
  }
  return entry.kind === "history" ? "disk.historyHelp" : "disk.sqliteHelp";
}
