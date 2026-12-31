import { invoke } from "@tauri-apps/api/core";

// crates/shoherd-service の api.rs と、crates/shoherd-core の型に合わせる。

export type Harness = "claude-code" | "codex" | "agy" | "grok" | "opencode";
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
  | "opencode-cli"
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
  | { kind: "none" | "thinking" | "compacting" | "stopped-by-user" | "stopped-by-shoherd" }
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
  /** プロジェクトを選ばずに始めた。場所がないのは、読めなかったからではない */
  hasNoProject: boolean;
  process: {
    state: "alive" | "shared" | "ended" | "unknown";
    pid: number | null;
    children: number;
    cpu: number | null;
    /** GPU 全体を100とした使用率。使っていないか、分からなければ 0 */
    gpu: number;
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

export interface ContextReading {
  /** 読んだ記録の印。次に渡すと、記録が変わったときだけ読む */
  mark: string;
  context: Context;
}

/** 今エージェントに送られている内容 */
export interface Context {
  tokens: number | null;
  limit: number | null;
  parts: ContextPart[];
}

export interface ContextPart {
  kind:
    | "summary"
    | "system"
    | "tools"
    | "instructions"
    | "skills"
    | "added"
    | "results"
    | "messages"
    | "remarks"
    | "past-summaries";
  /** 合計を、文字数から割り振った目安 */
  tokens: number;
  count: number;
  entries: ContextEntry[];
  /** 「メッセージ」の内訳。ほかの項目では空 */
  parts: ContextPart[];
}

export interface ContextEntry {
  id: string;
  /** 発言だけにある */
  author: "user" | "agent" | null;
  title: string | null;
  at: number | null;
  /** `null` なら、暗号化されていて読めない */
  text: string | null;
  /** 長いので、続きを省いた */
  cut: boolean;
}

/** 通信の種類 */
export type NetworkKind = "model" | "mcp" | "web" | "command" | "other";

/** モデルから応答をもらえなかった理由 */
export interface ModelFailure {
  /** HTTP の状態 */
  status: number | null;
  /** `ECONNRESET` など */
  code: string | null;
  attempt: number | null;
}

export type NetworkAction =
  | {
      kind: "model";
      model: string | null;
      /** 送ったトークンの数。`cached` を含む */
      input: number | null;
      cached: number | null;
      output: number | null;
      requestId: string | null;
      failure: ModelFailure | null;
    }
  | { kind: "mcp"; server: string; tool: string }
  | { kind: "web"; search: boolean; target: string; status: number | null }
  | { kind: "command"; command: string }
  | { kind: "other"; process: string; telemetry: boolean };

/** OS から測った分 */
export interface Measured {
  /** まとめた往復の数 */
  trips: number;
  sent: number;
  received: number;
  resent: number;
  rtt: number | null;
  /** 相手の IP アドレスとポート。通信の多い順 */
  remotes: string[];
  local: string | null;
  interface: string;
  /** `tcp4`、`quic6` など */
  protocol: string;
  /** 通信したプロセスから、親をたどったもの */
  kin: { pid: number; name: string }[];
  /** 1つのプロセスで動くいくつもの会話のうち、どれのものか分からない */
  shared: boolean;
  /** `step` 秒ごとの、送信と受信の量 */
  series: { step: number; values: [number, number][] };
}

/** 1往復の通信 */
export interface NetworkRow {
  id: string;
  at: number;
  duration: number | null;
  /** まだ続いている */
  live: boolean;
  host: string | null;
  action: NetworkAction;
  failed: boolean;
  /** 測っていなければ `null` */
  measured: Measured | null;
  /** この行より前は測っていないとき、測り始めた時刻 */
  measuredFrom: number | null;
}

/** 一覧での行の位置 */
export type NetworkPlace = Pick<NetworkRow, "at" | "id">;

/** 新しいほうから、この行まで、この行より古いもの、のどれを読むか */
type NetworkPart = "latest" | { until: NetworkPlace } | { before: NetworkPlace };

/** 送受信した内容の1件。通信は暗号化されているので、会話の記録から読んだもの。 */
export interface NetworkPiece {
  kind: "prompt" | "added" | "result" | "reply" | "thinking" | "call" | "input" | "output";
  title: string | null;
  text: string;
}

interface NetworkContents {
  /** これまでの会話も、まとめて送り直したか。記録になければ `null` */
  isWhole: boolean | null;
  sent: NetworkPiece[];
  received: NetworkPiece[];
}

export interface NetworkReading {
  mark: string;
  /** 新しい順 */
  rows: NetworkRow[];
  /** これより古い行があるか */
  more: boolean;
  /** 選んだ種類の、すべての行の数 */
  total: number;
  counts: Partial<Record<NetworkKind, number>>;
  sent: number;
  received: number;
}

/** CPU、GPU、メモリの使用量 */
export interface Footprint {
  /** 1コアを100とした使用率 */
  cpu: number;
  /** GPU 全体を100とした使用率 */
  gpu: number;
  memory: number;
}

export interface Snapshot {
  takenAt: number;
  ready: boolean;
  sessions: Session[];
  /** `hasGpu` は、セッションごとの GPU の使用率が分かる OS か */
  machine: { cores: number; memory: number; hasGpu: boolean };
  /** 直近5分の、監視中のセッションの合計。古い順で、測っていなかった間は `null` */
  recent: (Footprint | null)[];
}

export interface Settings {
  monitoring: boolean;
  claudeCode: boolean;
  codex: boolean;
  agy: boolean;
  grok: boolean;
  opencode: boolean;
  /** セッションを始めたアプリごとの、監視するか */
  chatGpt: boolean;
  antigravity: boolean;
  t3Code: boolean;
  orca: boolean;
  cmux: boolean;
  herdr: boolean;
  /** 一覧に出す、最後に動きがあってからの時間 */
  listedHours: number;
  claudeHome: string | null;
  codexHome: string | null;
  /** 別のアカウントで使う、ログの場所 */
  claudeOthers: string[];
  codexOthers: string[];
  /** コマンドの場所。なければ自動で見つける */
  claudeCommand: string | null;
  codexCommand: string | null;
  agyCommand: string | null;
  grokCommand: string | null;
  opencodeCommand: string | null;
  stalledMinutes: number;
  orphanSeconds: number;
  repeatMinutes: number;
  cpuWarning: number;
  gpuWarning: number;
  memoryWarningMb: number;
  notifyWarnings: boolean;
  notifyCompletion: boolean;
  notifyWaiting: boolean;
  completionSound: boolean;
  /** はじめから選べる音。標準の音なら `null` */
  soundPreset: SoundPreset | null;
  useCustomSound: boolean;
  /** 作った効果音の名前 */
  customSound: string | null;
  soundMaker: Maker | null;
  language: string;
  showInDock: boolean;
  trayAnimation: boolean;
  trayIcon: TrayIcon;
  /** 作ったアイコンの名前 */
  customIcon: string | null;
  iconMaker: Maker | null;
  /** 新しい版を自動で調べる */
  checkUpdates: boolean;
  /** MCP でつないだエージェントに、会話とメモリの中身を渡す */
  shareContents: boolean;
  welcomed: boolean;
}

/** `T` の値を持つ設定 */
export type KeyOf<T> = { [K in keyof Settings]: Settings[K] extends T ? K : never }[keyof Settings];
export type SwitchKey = KeyOf<boolean>;

/** 考える深さ。浅い順 */
export type Effort = "low" | "medium" | "high" | "xhigh" | "max";

/** 効果音やアイコンを頼む相手 */
export interface Maker {
  harness: Harness;
  /** 別のアカウントの場所。ふだん使うものなら `null` */
  home: string | null;
  /** モデルの ID。`null` なら、ツールの標準のもの */
  model: string | null;
  effort: Effort | null;
}

export interface Model {
  id: string;
  name: string;
  efforts: Effort[];
  defaultEffort: Effort | null;
  /** 前の世代のモデルか */
  older: boolean;
  /** まだ選んでいないときに使うモデルか */
  suggested: boolean;
}

/** ツールと、その1つのアカウント */
export interface Provider {
  harness: Harness;
  home: string | null;
  path: string;
  /** `path` があるか */
  exists: boolean;
  /** 設定で決めていないときに使うコマンド */
  foundCommand: string | null;
  /** 使うコマンドがあるか */
  installed: boolean;
  version: string | null;
  /** 分からなければ `null` */
  signedIn: boolean | null;
  canCreate: boolean;
  models: Model[];
}

/** ツールに、ShoHerd を MCP のサーバーとして登録してあるか */
export interface McpTool {
  harness: Harness;
  installed: boolean;
  /** 登録してあるアカウント */
  registered: "all" | "some" | "none";
  /** 登録するコマンド。すべてに登録してあれば、外すコマンド */
  command: string | null;
}

export type LoginResult = "signed-in" | "failed" | "timed-out" | "cancelled";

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
  /** 起動した時刻 */
  launchedAt: number;
  systemLanguage: string;
  sources: LogSource[];
  /** ツールのアイコン。この PC に入っているアプリの分だけある */
  appIcons: Partial<Record<Origin, string>>;
  toolIcons: Partial<Record<Harness, string>>;
}

export type DiskView = "storage" | "memory" | "history";
export type DiskSource =
  | "claude-code"
  | "codex"
  | "t3-code"
  | "claude-desktop"
  | "cmux"
  | "orca"
  | "agy"
  | "grok"
  | "opencode";
/** ツールが自分で管理しているデータの種類 */
export type ToolDataKind =
  | "virtual-machine"
  | "program"
  | "cache"
  | "log"
  | "attachment"
  | "sqlite"
  | "other";
export type DiskKind = ToolDataKind | "created-folder" | "memory" | "history";
type DiskLock = "database" | "managed" | "one-by-one";
/** エージェントが作ったフォルダの種類。移すと何を失うかが違う */
type FolderKind = "rebuildable" | "worktree" | "unknown";

export interface DiskPart {
  name: string;
  /** 名前の代わりに見せる、会話の題名 */
  title: string | null;
  bytes: number;
  /** 会話と、作ったフォルダの中のファイルが持つ */
  modifiedAt: number | null;
  /** テキストエディタで開けるファイルか */
  editable: boolean;
}

/** エージェントが作ったフォルダの中の1段分。フォルダの名前は `/` で終わる */
export interface DiskFolder {
  parts: DiskPart[];
  /** 省略する前の件数 */
  count: number;
}

/** セッションでエージェントが作ったもの。名前は絶対パス */
interface SessionFiles extends DiskFolder {
  mark: string;
  /** 省略したものも含む合計 */
  bytes: number;
}

export interface DiskEntry {
  id: string;
  source: DiskSource;
  kind: DiskKind;
  path: string | null;
  /** プロジェクトを選ばずに始めた会話か。`path` がなくても、読めなかったのではない */
  hasNoProject: boolean;
  /** すべてのディレクトリで共通のものか */
  isShared: boolean;
  location: string;
  title: string | null;
  bytes: number;
  modifiedAt: number | null;
  parts: DiskPart[];
  count: number;
  lock: DiskLock | null;
  /** エージェントが作ったフォルダだけが持つ */
  folder: FolderKind | null;
}

export interface DiskReport {
  measuredAt: number | null;
  entries: DiskEntry[];
  scanning: { done: number; total: number } | null;
  free: number | null;
  total: number | null;
}

type InUse = "running" | "unknown" | "project";

export interface CleanupPlan {
  planId: number;
  count: number;
  bytes: number;
  inUse: [InUse, number][];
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

/** メニューバーに出すアイコン。`custom` は、AI に作ってもらったもの */
export type TrayIcon = "sheep" | "dog" | "penguin" | "rocket" | "wave" | "custom";
export type SoundPreset = "xylophone" | "bell" | "fanfare";

/** アイコンの見本（`data:` の URL）。黒い線で、背景は透明 */
export interface IconPreview {
  moving: string;
  still: string;
}

interface IconPreviews {
  sheep: IconPreview | null;
  dog: IconPreview | null;
  penguin: IconPreview | null;
  rocket: IconPreview | null;
  custom: IconPreview | null;
}

export interface Created {
  name: string;
  /** 実際に作ったモデルの ID */
  model: string | null;
}

interface CreatedIcon extends Created {
  preview: IconPreview;
}

/** アプリの版と、見つけた新しい版 */
export interface Update {
  version: string;
  /** 自分を入れ替えられる形で動いているか */
  isSupported: boolean;
  checkedAt: number | null;
  offer: string | null;
  /** 入れ替えている間の、受け取った割合（0〜100） */
  progress: number | null;
}

/** 監視できるアプリ */
export type App = "chat-gpt" | "antigravity" | "t3-code" | "orca" | "cmux" | "herdr";
/** 「アプリについて」のリンクと、ダウンロードの案内 */
export type Link = "site" | "privacy" | "github" | "x" | "license" | Harness | App;

/** アイコン、背景を除いた羊、羊と名前 */
export type Logo = "icon" | "foreground" | "name";

export type OpenWith = "files" | "terminal" | "editor";
/** 行に表示しているパス、データの保存先、内訳の1つ（値はその名前） */
export type DiskPlace = "shown" | "storage" | { part: string };

type ApiError =
  | { kind: "read-only" | "not-found" | "no-editor" | "misplaced" | "unauthorized" }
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
  /** ブラウザで開く。行き先は Rust 側で決める */
  openLink: (link: Link) => call<null>("open-link", { link }),
  /** `seen` の印を取ったときからログが変わっていなければ `null` */
  context: (id: string, seen?: string) => call<ContextReading | null>("context", { id, seen }),
  /** 全文を、既定のテキストエディタで開く */
  openContext: (id: string) => call<null>("open-context", { id }),
  /** `kind` が `null` なら、すべての種類 */
  network: (id: string, kind: NetworkKind | null, part: NetworkPart, seen?: string) =>
    call<NetworkReading | null>("network", { id, kind, part, seen }),
  /** 選んだ場所に書き出す。取り消したら `false` */
  networkContents: (id: string, row: NetworkPlace) =>
    call<NetworkContents>("network-contents", { id, row: { at: row.at, id: row.id } }),
  exportNetwork: (id: string) => call<boolean>("export-network", { id }),
  sessionFiles: (id: string, seen?: string) =>
    call<SessionFiles | null>("session-files", { id, seen }),
  /** `path` は、`sessionFiles` のフォルダか、その中のフォルダ */
  sessionFolder: (id: string, path: string) => call<DiskFolder>("session-folder", { id, path }),
  openSessionFile: (id: string, path: string, openWith: OpenWith) =>
    call<null>("open-session-file", { id, path, with: openWith }),
  /** zip にまとめ、選んだ場所に保存する。取り消したら `false` */
  saveLogos: (logos: Logo[]) => call<boolean>("save-logos", { logos }),
  terminateTargets: (id: string) => call<Target[]>("terminate-targets", { id }),
  terminate: (id: string, force: boolean) => call<TerminateResult>("terminate", { id, force }),
  diskReport: (view: DiskView) => call<DiskReport>("disk-report", { view }),
  measure: (view: DiskView) => call<DiskReport>("measure", { view }),
  /** `part` は行のフォルダからの場所。空なら直下 */
  diskFolder: (entryId: string, part: string) => call<DiskFolder>("disk-folder", { entryId, part }),
  /** `part` は、会話履歴の行のうち1つの会話だけを移すときの、内訳の名前。 */
  planCleanup: (view: DiskView, entryId: string, part?: string) =>
    call<CleanupPlan>("plan-cleanup", { view, entryId, part }),
  planConversation: (id: string) => call<CleanupPlan>("plan-conversation", { id }),
  cleanup: (planId: number) => call<CleanupResult>("cleanup", { planId }),
  openDisk: (view: DiskView, entryId: string, openWith: OpenWith, place: DiskPlace) =>
    call<null>("open-disk", { view, entryId, with: openWith, place }),
  providers: () => call<Provider[]>("providers"),
  /** 入っているアプリと、そのアイコン */
  installedApps: () => call<Partial<Record<App, string | null>>>("installed-apps"),
  /** ブラウザでログインが終わるまで待つ */
  login: (harness: Harness, home: string | null) => call<LoginResult>("login", { harness, home }),
  /** ブラウザに出たコードを渡す。受け付けられずに待ち続けていれば `false` */
  enterLoginCode: (harness: Harness, home: string | null, code: string) =>
    call<boolean>("enter-login-code", { harness, home, code }),
  cancelLogin: (harness: Harness) => call<null>("cancel-login", { harness }),
  /** できなければ `false` */
  logout: (harness: Harness, home: string | null) => call<boolean>("logout", { harness, home }),
  /** `project` は登録先のプロジェクト。`null` なら、すべてのプロジェクト */
  mcpTools: (project: string | null) => call<McpTool[]>("mcp-tools", { project }),
  /** 最近使ったプロジェクト。新しい順 */
  mcpProjects: () => call<string[]>("mcp-projects"),
  pickMcpProject: () => call<string | null>("pick-mcp-project"),
  /** そのとおりにならなければ `false` */
  registerMcp: (harness: Harness, project: string | null, registered: boolean) =>
    call<boolean>("register-mcp", { harness, project, registered }),
  /** `McpTool` の `command` を、ターミナルで動かす */
  runMcpCommand: (harness: Harness, project: string | null) =>
    call<null>("run-mcp-command", { harness, project }),
  openMcpConfig: (harness: Harness, project: string | null) =>
    call<null>("open-mcp-config", { harness, project }),
  pickLogFolder: (harness: Harness) => call<string | null>("pick-log-folder", { harness }),
  pickCommand: (harness: Harness) => call<string | null>("pick-command", { harness }),
  autostart: () => call<boolean>("autostart"),
  setAutostart: (enabled: boolean) => call<null>("set-autostart", { enabled }),
  previewSound: () => call<null>("preview-sound"),
  createSound: (maker: Maker, request: string) => call<Created>("create-sound", { maker, request }),
  previewCreatedSound: () => call<null>("preview-created-sound"),
  adoptSound: () => call<null>("adopt-sound"),
  createIcon: (maker: Maker, request: string, refine: boolean) =>
    call<CreatedIcon>("create-icon", { maker, request, refine }),
  iconPreviews: () => call<IconPreviews>("icon-previews"),
  adoptIcon: () => call<null>("adopt-icon"),
  update: () => call<Update>("update"),
  checkUpdate: () => call<Update>("check-update"),
  /** 入れ替えられたら、アプリが開き直す */
  installUpdate: () => call<null>("install-update"),
};

export const isApiError = (error: unknown): error is ApiError =>
  typeof error === "object" && error !== null && "kind" in error;
