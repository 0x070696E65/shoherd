import { invoke } from "@tauri-apps/api/core";

// crates/capataz-service の api.rs と、crates/capataz-core の型に合わせる。

export type Harness = "claude-code" | "codex" | "agy" | "grok";
export type Origin =
  | "claude-cli"
  | "codex-cli"
  | "chat-gpt"
  | "t3-code"
  | "orca"
  | "cmux"
  | "herdr"
  | "agy-cli"
  | "antigravity"
  | "grok-cli"
  | "vs-code"
  | "unknown";
export type Status =
  | "running"
  | "compacting"
  | "waiting"
  | "stalled"
  | "limited"
  | "orphan"
  | "interrupted"
  | "stopped"
  | "completed";
type TerminateBlock =
  | "ended"
  | "shared"
  | "unknown"
  | "duplicated"
  | "own-ancestor"
  | "in-progress";

export interface ToolCall {
  name: string;
  detail: string | null;
}

export type Summary =
  | { kind: "none" | "compacting" | "stopped-by-user" | "stopped-by-capataz" }
  | { kind: "tool"; call: ToolCall }
  | { kind: "text" | "question"; text: string }
  | { kind: "background-agents" | "background-tasks"; count: number }
  | { kind: "no-output"; call: ToolCall | null; since: number }
  | { kind: "limited"; limit: "usage" | "rate" | "context" | "unknown"; resetsAt: number | null }
  | { kind: "orphan"; leftovers: { pid: number; command: string }[] }
  | { kind: "interrupted"; last: ToolCall | null };

export interface UsageWindow {
  minutes: number | null;
  usedPercent: number;
  resetsAt: number | null;
}

export interface Session {
  id: string;
  harness: Harness;
  sessionId: string;
  origin: Origin;
  title: string | null;
  status: Status;
  summary: Summary;
  lastIo: number;
  turnStartedAt: number | null;
  finishedAt: number | null;
  lastDuration: number | null;
  contextTokens: number | null;
  usage: UsageWindow[];
  cwd: string | null;
  worktree: string | null;
  project: string;
  process: {
    state: "alive" | "shared" | "ended" | "unknown";
    pid: number | null;
    children: number;
    cpu: number | null;
    memory: number | null;
    blocked: TerminateBlock | null;
  };
  conflicts: string[];
  delegation: { parentTitle: string | null; childrenDone: number; childrenTotal: number } | null;
  excluded: boolean;
  color: MarkColor | null;
  /** 完了したことを、まだ見ていないか */
  unread: boolean;
}

/** 利用者が行に付ける印の色 */
export type MarkColor = "red" | "orange" | "yellow" | "green" | "blue" | "purple" | "gray";

export interface Snapshot {
  takenAt: number;
  ready: boolean;
  sessions: Session[];
  machine: { cores: number; memory: number };
}

export interface Settings {
  monitoring: boolean;
  claudeCode: boolean;
  codex: boolean;
  agy: boolean;
  grok: boolean;
  t3Code: boolean;
  cmux: boolean;
  claudeHome: string | null;
  codexHome: string | null;
  stalledMinutes: number;
  orphanSeconds: number;
  repeatMinutes: number;
  cpuWarning: number;
  memoryWarningMb: number;
  notifyWarnings: boolean;
  notifyCompletion: boolean;
  completionSound: boolean;
  useCustomSound: boolean;
  /** 作った効果音の名前 */
  customSound: string | null;
  language: string;
  showInDock: boolean;
  trayAnimation: boolean;
  useCustomIcon: boolean;
  /** 作ったアイコンの名前 */
  customIcon: string | null;
  welcomed: boolean;
}

export interface LogSource {
  harness: Harness;
  label: string;
  path: string;
  state: "found" | "missing" | "unreadable";
  log_files?: number;
  unreadable?: number;
  reason?: string;
}

export interface Info {
  platform: string;
  home: string | null;
  readOnly: boolean;
  systemLanguage: string;
  sources: LogSource[];
  /** ツールのアイコン。この PC に入っているアプリの分だけある */
  appIcons: Partial<Record<Origin, string>>;
}

export type DiskView = "storage" | "memory" | "history";
export type DiskSource =
  | "claude-code"
  | "codex"
  | "t3-code"
  | "claude-desktop"
  | "cmux"
  | "agy"
  | "grok";
/** ツールが自分で管理しているデータの種類 */
export type ToolDataKind =
  | "virtual-machine"
  | "program"
  | "cache"
  | "log"
  | "attachment"
  | "sqlite"
  | "other";
export type DiskKind = ToolDataKind | "created-file" | "created-folder" | "memory" | "history";
type DiskLock = "database" | "managed" | "worktree" | "tracked" | "replaced" | "unverified";

export interface DiskPart {
  name: string;
  bytes: number;
  /** 会話だけが持つ */
  modifiedAt: number | null;
  /** テキストエディタで開けるファイルか */
  editable: boolean;
}

export interface DiskEntry {
  id: string;
  source: DiskSource;
  kind: DiskKind;
  path: string | null;
  location: string;
  title: string | null;
  bytes: number;
  modifiedAt: number | null;
  /** `path` が、テキストエディタで開けるファイルか */
  editable: boolean;
  parts: DiskPart[];
  count: number;
  lock: DiskLock | null;
}

export interface DiskReport {
  measuredAt: number | null;
  entries: DiskEntry[];
  scanning: { done: number; total: number } | null;
  free: number | null;
  total: number | null;
}

type InUse = "running" | "recent" | "unknown";

export interface CleanupPlan {
  planId: number;
  count: number;
  bytes: number;
  inUse: [InUse, number][];
  changed: boolean;
}

interface CleanupResult {
  aborted: boolean;
  moved: number;
  failed: number;
  skipped: number;
}

export interface Target {
  pid: number;
  command: string;
}

type TerminateResult =
  | { kind: "ended" | "unconfirmed" }
  | { kind: "remaining"; targets: Target[]; denied: number };

/** アイコンの見本（`data:` の URL）。黒い線で、背景は透明 */
export interface IconPreview {
  moving: string;
  still: string;
}

interface CreatedIcon {
  name: string;
  preview: IconPreview;
}

export type OpenWith = "files" | "terminal" | "editor";
/** 行に表示しているパス、データの保存先、内訳の1つ（値はその名前） */
export type DiskPlace = "shown" | "storage" | { part: string };

type ApiError =
  | { kind: "read-only" | "not-found" }
  | { kind: "blocked"; detail: TerminateBlock }
  | { kind: "sound" | "icon"; detail: "busy" | "timeout" | "refused" | "unusable" }
  | { kind: "failed"; detail: string };

const call = <T>(type: string, args: object = {}) =>
  invoke<T>("call", { request: { type, ...args } });

export const api = {
  snapshot: () => call<Snapshot>("snapshot"),
  info: () => call<Info>("info"),
  settings: () => call<Settings>("settings"),
  updateSettings: (settings: Settings) => call<Settings>("update-settings", { settings }),
  setExcluded: (ids: string[], excluded: boolean) => call<null>("set-excluded", { ids, excluded }),
  setColor: (id: string, color: MarkColor | null) => call<null>("set-color", { id, color }),
  openSession: (id: string) => call<null>("open-session", { id }),
  openWorkspace: (id: string, openWith: OpenWith) =>
    call<null>("open-workspace", { id, with: openWith }),
  terminateTargets: (id: string) => call<Target[]>("terminate-targets", { id }),
  terminate: (id: string, force: boolean) => call<TerminateResult>("terminate", { id, force }),
  diskReport: (view: DiskView) => call<DiskReport>("disk-report", { view }),
  measure: (view: DiskView) => call<DiskReport>("measure", { view }),
  /** `part` は、会話履歴の行のうち1つの会話だけを移すときの、内訳の名前。 */
  planCleanup: (view: DiskView, entryId: string, part?: string) =>
    call<CleanupPlan>("plan-cleanup", { view, entryId, part }),
  planConversation: (id: string) => call<CleanupPlan>("plan-conversation", { id }),
  cleanup: (planId: number) => call<CleanupResult>("cleanup", { planId }),
  openDisk: (view: DiskView, entryId: string, openWith: OpenWith, place: DiskPlace) =>
    call<null>("open-disk", { view, entryId, with: openWith, place }),
  pickLogFolder: (harness: Harness) => call<string | null>("pick-log-folder", { harness }),
  autostart: () => call<boolean>("autostart"),
  setAutostart: (enabled: boolean) => call<null>("set-autostart", { enabled }),
  previewSound: () => call<null>("preview-sound"),
  designers: () => call<Harness[]>("designers"),
  createSound: (harness: Harness, request: string) =>
    call<{ name: string }>("create-sound", { harness, request }),
  previewCreatedSound: () => call<null>("preview-created-sound"),
  adoptSound: () => call<null>("adopt-sound"),
  createIcon: (harness: Harness, request: string, refine: boolean) =>
    call<CreatedIcon>("create-icon", { harness, request, refine }),
  customIcon: () => call<IconPreview | null>("custom-icon"),
  adoptIcon: () => call<null>("adopt-icon"),
};

export const isApiError = (error: unknown): error is ApiError =>
  typeof error === "object" && error !== null && "kind" in error;
