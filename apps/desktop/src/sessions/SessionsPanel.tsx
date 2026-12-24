import {
  ArrowDownUp,
  ChevronDown,
  LayoutGrid,
  List,
  ListFilter,
  SquareCheck,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { api, type Info, type MarkColor, type Session, type Settings, type Snapshot } from "../api";
import { describeError } from "../common/errors";
import { formatCpu, formatMemory } from "../common/format";
import { useT } from "../common/i18n";
import { Menu, type Anchor } from "../common/Menu";
import { isRecord, isStrings, oneOf, useStored } from "../common/stored";
import { useToast } from "../common/toast";
import { CleanupDialog } from "../disk/CleanupDialog";
import { ColorPicker } from "./ColorPicker";
import { SessionMenu, WorkspaceMenu } from "./SessionMenus";
import { Metric, SessionRow, type RowActions } from "./SessionRow";
import { TerminateDialog } from "./TerminateDialog";
import { conversationNote, sourceName } from "./text";
import { useDragSort } from "./useDragSort";
import { useStatusAnimation } from "./useStatusAnimation";
import {
  comparator,
  isUnread,
  matchesState,
  matchesTool,
  mergeManualOrder,
  SORTS,
  STATE_TABS,
  TOOLS,
  totalUsage,
  type Sort,
  type StateTab,
  type Tool,
} from "./view";

const COLUMNS = { pc: [2, 3, 4, 5, 6], tablet: [2, 3, 4], mobile: [2] };
const DEFAULT_COLUMNS = { pc: 4, tablet: 3, mobile: 2 };
type Screen = keyof typeof COLUMNS;

const isColumns = (value: unknown): value is Record<Screen, number> =>
  isRecord(value) &&
  (Object.keys(COLUMNS) as Screen[]).every((size) => COLUMNS[size].includes(value[size]));

const MB = 1024 * 1024;

interface Props {
  snapshot: Snapshot;
  settings: Settings;
  info: Info;
  refresh: () => Promise<unknown>;
  /** 確認済みの完了の時刻 */
  seen: Record<string, number>;
  /** 元のツールを開く */
  openSource: (session: Session) => void;
}

type Open =
  | { kind: "menu" | "workspace" | "colors"; id: string; anchor: Anchor }
  | { kind: "terminate" | "trash"; session: Session };

export function SessionsPanel(props: Props) {
  const { snapshot, settings, info, refresh, seen, openSource } = props;
  const t = useT();
  const toast = useToast();
  const list = useRef<HTMLDivElement>(null);
  const [tab, setTab] = useStored<StateTab>("tab", "all", oneOf(STATE_TABS));
  const [storedTool, setTool] = useStored<Tool>("tool", "all", oneOf(TOOLS));
  const [sort, setSort] = useStored<Sort>("sort", "recent", oneOf(SORTS));
  const [manual, setManual] = useStored<string[]>("manualOrder", [], isStrings);
  const [collapsed, setCollapsed] = useStored<string[]>("collapsed", ["excluded"], isStrings);
  const [mode, setMode] = useStored<"list" | "grid">("view", "list", oneOf(["list", "grid"]));
  const [columns, setColumns] = useStored("columns", DEFAULT_COLUMNS, isColumns);
  const since = useUnreadSince();
  const screen = useScreen();
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const [open, setOpen] = useState<Open>();

  // 無効にしたツールの絞り込みは、初期値に戻す。
  // cmux は macOS にしかない。
  const usesCmux = info.platform === "macos" && settings.cmux;
  const isOff =
    (storedTool === "t3" && !settings.t3Code) || (storedTool === "cmux" && !usesCmux);
  const tool = isOff ? "all" : storedTool;
  useEffect(() => {
    if (tool !== storedTool) setTool(tool);
  }, [tool, storedTool, setTool]);

  const { sessions } = snapshot;
  const compare = useMemo(() => comparator(sort, manual, t.language), [sort, manual, t.language]);
  const watched = useMemo(
    () => sessions.filter((session) => !session.excluded).sort(compare),
    [sessions, compare],
  );
  const available = watched.filter((session) => matchesTool(session, tool));
  const matching = available.filter((session) => matchesState(session, tab));
  const excluded = sessions
    .filter((session) => session.excluded && matchesTool(session, tool))
    .sort(compare);
  const byId = new Map(sessions.map((session) => [session.id, session]));
  const titleOf = (session?: Session) => session?.title ?? t("session.untitled");

  const { order, lifted, ...dragging } = useDragSort({
    list,
    ids: matching.map((session) => session.id),
    grid: mode === "grid",
    disabled: selecting,
    onDrop: (visible) => {
      setManual(
        mergeManualOrder(
          watched.map((session) => session.id),
          visible,
        ),
      );
      if (sort !== "manual") toast(t("sort.switched"));
      setSort("manual");
    },
    onHold: (id, x, y) => setOpen({ kind: "menu", id, anchor: { x, y } }),
  });
  const rows = order
    ? [...matching].sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id))
    : matching;
  useStatusAnimation(list, rows, order !== undefined);

  // 絞り込みで見えなくなった行を、気付かずに除外しない。
  const chosen = selected.filter((id) => matching.some((session) => session.id === id));
  if (chosen.length < selected.length) setSelected(chosen);
  const allChosen = matching.length > 0 && chosen.length === matching.length;
  const stopSelecting = () => {
    setSelecting(false);
    setSelected([]);
  };
  useEffect(() => {
    if (!selecting || open) return;
    const cancel = (event: KeyboardEvent) => {
      if (event.key === "Escape") stopSelecting();
    };
    addEventListener("keydown", cancel);
    return () => removeEventListener("keydown", cancel);
  }, [selecting, open]);

  const setExcluded = async (ids: string[], exclude: boolean) => {
    try {
      await api.setExcluded(ids, exclude);
    } catch (error) {
      toast(t("settings.failed", { reason: describeError(error, t) }));
      return;
    }
    await refresh();
    const key = exclude ? "exclude.done" : "exclude.undone";
    const text = ids.length > 1 ? t(`${key}Many`, { count: ids.length }) : t(key);
    toast(text, exclude ? () => setExcluded(ids, false) : undefined);
  };

  const setColor = async (id: string, color: MarkColor | null) => {
    try {
      await api.setColor(id, color);
      await refresh();
    } catch (error) {
      toast(t("settings.failed", { reason: describeError(error, t) }));
    }
  };

  const actions: RowActions = {
    open: openSource,
    toggle: (id) =>
      setSelected(chosen.includes(id) ? chosen.filter((one) => one !== id) : [...chosen, id]),
    showMenu: (session, event, fromButton) => {
      const rect = event.currentTarget.getBoundingClientRect();
      const anchor = fromButton
        ? { x: rect.right, y: rect.bottom, top: rect.top, alignRight: true }
        : { x: event.clientX, y: event.clientY };
      setOpen({ kind: "menu", id: session.id, anchor });
    },
    showColors: (session, button) => {
      const rect = button.getBoundingClientRect();
      const anchor = { x: rect.left, y: rect.bottom + 4, top: rect.top - 4 };
      setOpen({ kind: "colors", id: session.id, anchor });
    },
    showWorkspaceMenu: (session, button) => {
      const rect = button.getBoundingClientRect();
      const anchor = { x: rect.left, y: rect.bottom + 4, top: rect.top - 4 };
      setOpen({ kind: "workspace", id: session.id, anchor });
    },
  };

  const menuSession = open && "id" in open ? byId.get(open.id) : undefined;
  const closeMenu = () => setOpen((now) => (now && "id" in now ? undefined : now));
  const fileManager = info.platform === "macos" ? "Finder" : t("menu.fileManager");

  const grid = (
    <div className="session-grid">
      {rows.map((session) => (
        <SessionRow
          key={session.id}
          session={session}
          takenAt={snapshot.takenAt}
          icon={info.appIcons[session.origin]}
          peers={session.conflicts.map((id) => titleOf(byId.get(id)))}
          selecting={selecting}
          selected={chosen.includes(session.id)}
          unread={isUnread(session, seen, since)}
          lifted={lifted === session.id}
          paused={!settings.monitoring}
          cpuWarning={settings.cpuWarning}
          memoryWarning={settings.memoryWarningMb * MB}
          actions={actions}
        />
      ))}
    </div>
  );
  const excludedRows = excluded.map((session) => (
    <div className="excluded-row" key={session.id}>
      <div>
        <div className="setting-label">{titleOf(session)}</div>
        <div className="summary">
          {session.project} · {sourceName(session)}
        </div>
      </div>
      <button type="button" className="btn" onClick={() => setExcluded([session.id], false)}>
        {t("exclude.resume")}
      </button>
    </div>
  ));
  const toggleGroup = (name: string) =>
    setCollapsed(
      collapsed.includes(name) ? collapsed.filter((one) => one !== name) : [...collapsed, name],
    );

  const listStyle = Object.fromEntries(
    Object.entries(columns).map(([size, count]) => [`--cols-${size}`, count]),
  ) as CSSProperties;
  const listClass = [mode === "grid" && "grid", selecting && "selecting"].filter(Boolean).join(" ");
  const enabled = [settings.claudeCode, settings.codex, settings.t3Code, usesCmux];
  const sources = enabled.filter(Boolean).length;

  return (
    <section className="panel" aria-label={t("nav.sessions")}>
      <div className="topbar">
        <h2>
          {t("nav.sessions")} <span className="session-count">{matching.length}</span>
        </h2>
        <label className="tool">
          <ListFilter size={16} strokeWidth={1.7} aria-hidden />
          <select
            aria-label={t("tool.label")}
            value={tool}
            onChange={(event) => setTool(event.target.value as Tool)}
          >
            <option value="all">{t("tool.all")}</option>
            <optgroup label={t("tool.harness")}>
              <option value="claude">Claude Code</option>
              <option value="codex">Codex</option>
              <option value="chatgpt">ChatGPT</option>
            </optgroup>
            <optgroup label={t("tool.orchestrator")}>
              {settings.t3Code && <option value="t3">T3 Code</option>}
              <option value="orca">Orca</option>
              {usesCmux && <option value="cmux">cmux</option>}
            </optgroup>
          </select>
        </label>
        <label className="tool sort">
          <ArrowDownUp size={16} strokeWidth={1.7} aria-hidden />
          <select
            aria-label={t("sort.label")}
            value={sort}
            onChange={(event) => setSort(event.target.value as Sort)}
          >
            {SORTS.map((value) => (
              <option key={value} value={value}>
                {t(`sort.${value}`)}
              </option>
            ))}
          </select>
        </label>
        {mode === "grid" && COLUMNS[screen].length > 1 && (
          <label className="cols-control">
            <select
              aria-label={t("view.columnsLabel")}
              value={columns[screen]}
              onChange={(event) =>
                setColumns({ ...columns, [screen]: Number(event.target.value) })
              }
            >
              {COLUMNS[screen].map((count) => (
                <option key={count} value={count}>
                  {t("view.columns", { count })}
                </option>
              ))}
            </select>
          </label>
        )}
        <div className="view-toggle" role="group" aria-label={t("view.label")}>
          {(["list", "grid"] as const).map((value) => {
            const Icon = value === "list" ? List : LayoutGrid;
            return (
              <button
                key={value}
                type="button"
                aria-pressed={mode === value}
                title={t(`view.${value}`)}
                aria-label={t(`view.${value}`)}
                onClick={() => setMode(value)}
              >
                <Icon size={15} aria-hidden />
              </button>
            );
          })}
        </div>
        <button
          type="button"
          className="select-toggle"
          aria-label={t("select.start")}
          aria-pressed={selecting}
          onClick={() => (selecting ? stopSelecting() : setSelecting(true))}
        >
          <SquareCheck size={15} strokeWidth={1.8} aria-hidden />
          <span>{t("select.start")}</span>
        </button>
      </div>

      <div className="filter-bar">
        <div className="state-tabs" role="group" aria-label={t("tabs.label")}>
          {STATE_TABS.map((value) => (
            <button
              key={value}
              type="button"
              className="state-tab"
              aria-pressed={tab === value}
              onClick={() => setTab(value)}
            >
              {tabLabel(value, t)}
              <span>{available.filter((session) => matchesState(session, value)).length}</span>
            </button>
          ))}
        </div>
      </div>

      <div className={`session-list ${listClass}`} style={listStyle} ref={list} {...dragging}>
        {tab !== "all" && rows.length > 0 && grid}
        {tab === "all" && rows.length > 0 && (
          <Group
            label={t("group.watching")}
            count={rows.length}
            open={!collapsed.includes("watching")}
            onToggle={() => toggleGroup("watching")}
            aside={<WholeUsage sessions={rows} machine={snapshot.machine} />}
          >
            {grid}
          </Group>
        )}
        {tab === "all" && excluded.length > 0 && (
          <Group
            label={t("group.excluded")}
            count={excluded.length}
            open={!collapsed.includes("excluded")}
            onToggle={() => toggleGroup("excluded")}
          >
            {excludedRows}
          </Group>
        )}
        {rows.length === 0 && (tab !== "all" || excluded.length === 0) && (
          <p className="group">{t(snapshot.ready ? "group.empty" : "monitor.starting")}</p>
        )}
      </div>

      {selecting && (
        <div className="select-bar">
          <span className="select-count" aria-live="polite">
            {t("select.count", { count: chosen.length })}
          </span>
          <button type="button" className="btn" onClick={stopSelecting}>
            {t("common.cancel")}
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => setSelected(allChosen ? [] : matching.map((session) => session.id))}
          >
            {t(allChosen ? "select.none" : "select.all")}
          </button>
          <button
            type="button"
            className="btn danger"
            disabled={chosen.length === 0}
            onClick={() => {
              stopSelecting();
              setExcluded(chosen, true);
            }}
          >
            {chosen.length
              ? t("select.excludeCount", { count: chosen.length })
              : t("select.exclude")}
          </button>
        </div>
      )}

      <footer className="live-state">
        <span className={settings.monitoring ? "pulse" : "pulse paused"} />
        <span>{t(settings.monitoring ? "monitor.watching" : "monitor.paused")}</span>
        <span className="sources">{t("monitor.sources", { count: sources })}</span>
      </footer>

      {open?.kind === "menu" && menuSession && (
        <SessionMenu
          session={menuSession}
          anchor={open.anchor}
          readOnly={info.readOnly}
          onClose={closeMenu}
          onOpen={() => openSource(menuSession)}
          onTerminate={() => setOpen({ kind: "terminate", session: menuSession })}
          onExclude={() => setExcluded([menuSession.id], true)}
          onTrash={() => setOpen({ kind: "trash", session: menuSession })}
          onColor={(color) => setColor(menuSession.id, color)}
        />
      )}
      {open?.kind === "colors" && menuSession && (
        <Menu label={t("color.label")} anchor={open.anchor} onClose={closeMenu}>
          <ColorPicker
            focused
            value={menuSession.color}
            onSelect={(color) => setColor(menuSession.id, color)}
          />
        </Menu>
      )}
      {open?.kind === "workspace" && menuSession && (
        <WorkspaceMenu
          session={menuSession}
          anchor={open.anchor}
          fileManager={fileManager}
          onClose={closeMenu}
          onOpenSource={() => openSource(menuSession)}
          onOpenWith={(openWith) =>
            api
              .openWorkspace(menuSession.id, openWith)
              .catch((error) => toast(t("open.failed", { reason: describeError(error, t) })))
          }
          onCopy={(text) =>
            navigator.clipboard.writeText(text).then(
              () => toast(t("menu.copied")),
              (error) => toast(String(error)),
            )
          }
        />
      )}
      {open?.kind === "terminate" && (
        <TerminateDialog
          session={open.session}
          home={info.home}
          onClose={() => setOpen(undefined)}
          onDone={refresh}
        />
      )}
      {open?.kind === "trash" && (
        <CleanupDialog
          prepare={() => api.planConversation(open.session.id)}
          target={() => `${open.session.project} / ${titleOf(open.session)}`}
          note={conversationNote(open.session, t)}
          onClose={() => setOpen(undefined)}
          onDone={refresh}
        />
      )}
    </section>
  );
}

function tabLabel(tab: StateTab, t: ReturnType<typeof useT>): string {
  if (tab === "all") return t("tabs.all");
  if (tab === "running") return t("tabs.active");
  if (tab === "completed" || tab === "conflict") return t(`status.${tab}`);
  const status = tab.slice("status:".length) as "running" | "waiting" | "stalled";
  return t(`status.${status}`);
}

interface GroupProps {
  label: string;
  count: number;
  open: boolean;
  onToggle: () => void;
  aside?: React.ReactNode;
  children: React.ReactNode;
}

function Group({ label, count, open, onToggle, aside, children }: GroupProps) {
  return (
    <>
      <h2 className="group">
        <button type="button" className="group-toggle" aria-expanded={open} onClick={onToggle}>
          <ChevronDown size={14} aria-hidden />
          {label}
          <span>{count}</span>
          {aside}
        </button>
      </h2>
      <div hidden={!open}>{children}</div>
    </>
  );
}

function WholeUsage({ sessions, machine }: { sessions: Session[]; machine: Snapshot["machine"] }) {
  const t = useT();
  const { cpu, memory, count } = totalUsage(sessions);
  if (!machine.cores || !machine.memory) return null;
  const percent = (rate: number) => (rate < 10 ? `${rate.toFixed(1)}%` : formatCpu(rate));
  return (
    <span className="group-usage">
      {t("usage.whole")}
      <Metric
        kind="cpu"
        value={formatCpu(cpu)}
        tip={t("usage.wholeCpu", { count })}
        note={t("usage.wholeCpuNote", {
          cores: machine.cores,
          rate: percent(cpu / machine.cores),
        })}
      />
      <Metric
        kind="memory"
        value={formatMemory(memory)}
        tip={t("usage.wholeMemory", { count })}
        note={t("usage.wholeMemoryNote", {
          total: formatMemory(machine.memory),
          rate: percent((memory / machine.memory) * 100),
        })}
      />
    </span>
  );
}

/** 初めて起動した時刻。それより前の完了まで「未確認」にしない。 */
function useUnreadSince(): number {
  const [since, setSince] = useStored(
    "unreadSince",
    0,
    (value): value is number => typeof value === "number" && value > 0,
  );
  const [firstRun] = useState(Date.now);
  useEffect(() => {
    if (!since) setSince(firstRun);
  }, [since, setSince, firstRun]);
  return since || firstRun;
}

const QUERIES: [Screen, string][] = [
  ["mobile", "(max-width: 640px)"],
  ["tablet", "(max-width: 1023px)"],
];

function currentScreen(): Screen {
  return QUERIES.find(([, query]) => matchMedia(query).matches)?.[0] ?? "pc";
}

function useScreen(): Screen {
  const [screen, setScreen] = useState(currentScreen);
  useEffect(() => {
    const update = () => setScreen(currentScreen());
    const queries = QUERIES.map(([, query]) => matchMedia(query));
    for (const query of queries) query.addEventListener("change", update);
    return () => {
      for (const query of queries) query.removeEventListener("change", update);
    };
  }, []);
  return screen;
}
