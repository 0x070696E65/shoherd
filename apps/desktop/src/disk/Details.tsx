import { Trash2 } from "lucide-react";
import {
  api,
  type DiskEntry,
  type DiskKind,
  type DiskPart,
  type DiskPlace,
  type OpenWith,
} from "../api";
import { useT, type Key, type Translator } from "../common/i18n";
import { isPermanent, isToolData, SOURCE_NAMES } from "./text";
import { Files, PartCells, Rest, type OpenPart } from "./Tree";

interface DetailsProps {
  id: string;
  entry: DiskEntry;
  now: number;
  shorten: (path: string) => string;
  readOnly: boolean;
  onOpen: (place: DiskPlace, target?: OpenWith) => void;
  onCleanup: (part: DiskPart) => void;
}

/** 行を開いたときに、その下に出す内訳。 */
export function Details(props: DetailsProps) {
  const { id, entry, now, shorten, readOnly, onOpen, onCleanup } = props;
  const t = useT();
  const open: OpenPart = (name, target) => onOpen({ part: name }, target);
  if (entry.kind === "created-folder") {
    const load = (folder: string) => api.diskFolder(entry.id, folder);
    return (
      <div id={id} className="disk-details">
        <ul className="disk-tree">
          <Files tree={{ id: [entry.id, now], load, now, onOpen: open }} folder="" depth={0} />
        </ul>
      </div>
    );
  }
  return (
    <div id={id} className="disk-details">
      {help(entry, t).map((text) => (
        <p key={text}>{text}</p>
      ))}
      <ul>
        {entry.parts.map((part) => (
          <li key={part.name}>
            <PartCells
              part={part}
              name={part.title ?? shorten(part.name)}
              now={now}
              // OpenCode の会話には、開くファイルがない。
              onOpen={isPermanent(entry) ? undefined : open}
            />
            {entry.kind === "history" && (
              <button
                type="button"
                className="disk-icon cleanup"
                aria-label={t(isPermanent(entry) ? "disk.deleteLabel" : "disk.cleanupLabel", {
                  path: part.title ?? shorten(part.name),
                })}
                title={t(readOnly ? "app.readOnlyNote" : "cleanup.confirm")}
                aria-disabled={readOnly}
                onClick={() => onCleanup(part)}
              >
                <Trash2 size={14} strokeWidth={1.8} aria-hidden />
              </button>
            )}
          </li>
        ))}
        <Rest count={entry.count - entry.parts.length} />
      </ul>
      {!isToolData(entry) && <p>{t("disk.location", { path: shorten(entry.location) })}</p>}
    </div>
  );
}

const LABELS: Partial<Record<DiskKind, Key>> = {
  "created-folder": "disk.folderDetails",
  memory: "disk.memoryDetails",
  history: "disk.historyDetails",
};

export const detailsLabel = (kind: DiskKind): Key => LABELS[kind] ?? "disk.whatIsThis";

/** 何のデータかと、減らし方。 */
function help(entry: DiskEntry, t: Translator): string[] {
  if (isToolData(entry)) {
    const isClaudeApp = entry.source === "claude-desktop";
    return [
      t(`disk.about.${entry.kind}`),
      t(isClaudeApp ? "disk.reduce.claude-desktop" : "disk.reduce.other"),
    ];
  }
  // ほかのディレクトリにも関わる。
  return entry.isShared ? [t("disk.sharedMemoryHelp", { app: SOURCE_NAMES[entry.source] })] : [];
}
