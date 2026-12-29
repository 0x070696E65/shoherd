import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { ChevronRight, SquareArrowOutUpRight, Trash2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import {
  api,
  type DiskEntry,
  type DiskKind,
  type DiskPart,
  type DiskPlace,
  type OpenWith,
} from "../api";
import { Bone } from "../common/Bone";
import { describeError } from "../common/errors";
import { formatSize, formatTime } from "../common/format";
import { useT, type Key, type Translator } from "../common/i18n";
import { isPermanent, isToolData, SOURCE_NAMES } from "./text";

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
  if (entry.kind === "created-folder") {
    return (
      <div id={id} className="disk-details">
        <ul className="disk-tree">
          <Files entryId={entry.id} folder="" depth={0} now={now} onOpen={onOpen} />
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
              onOpen={isPermanent(entry) ? undefined : onOpen}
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

interface FilesProps extends Pick<DetailsProps, "now" | "onOpen"> {
  entryId: string;
  /** 行のフォルダからの場所。直下なら空で、ほかは `/` で終わる */
  folder: string;
  depth: number;
}

/** フォルダの中の1段分。開いたときに調べ、計測し直したら新しくする。 */
function Files({ entryId, folder, depth, now, onOpen }: FilesProps) {
  const t = useT();
  const { data, error } = useQuery({
    queryKey: ["disk-folder", entryId, folder, now],
    queryFn: () => api.diskFolder(entryId, folder),
    placeholderData: keepPreviousData,
    gcTime: 0,
  });
  if (error) return <Note depth={depth}>{describeError(error, t)}</Note>;
  if (!data) {
    return (
      <Note depth={depth}>
        <span className="skeleton">
          <Bone width="180px" />
        </span>
      </Note>
    );
  }
  if (data.count === 0) return <Note depth={depth}>{t("disk.empty")}</Note>;
  return (
    <>
      {data.parts.map((part) => (
        <File
          key={part.name}
          entryId={entryId}
          part={{ ...part, name: folder + part.name }}
          name={part.name}
          depth={depth}
          now={now}
          onOpen={onOpen}
        />
      ))}
      <Rest count={data.count - data.parts.length} depth={depth} />
    </>
  );
}

interface FileProps extends Omit<FilesProps, "folder"> {
  part: DiskPart;
  name: string;
}

function File({ entryId, part, name, depth, now, onOpen }: FileProps) {
  const [isOpen, setIsOpen] = useState(false);
  const isFolder = name.endsWith("/");
  return (
    <>
      <li
        className={isFolder ? "disk-branch" : undefined}
        onClick={(event) => {
          // 行と同じく、名前は開き、ほかの場所は中を開閉する。
          const isButton = (event.target as Element).closest(".disk-path, .disk-edit");
          if (isFolder && !isButton && !isSelecting()) setIsOpen(!isOpen);
        }}
      >
        <PartCells part={part} name={name} depth={depth} now={now} onOpen={onOpen}>
          {isFolder ? (
            <button
              type="button"
              className="disk-twig"
              aria-label={part.name}
              aria-expanded={isOpen}
            >
              <ChevronRight size={13} aria-hidden />
            </button>
          ) : (
            <span className="disk-twig" />
          )}
        </PartCells>
      </li>
      {isOpen && (
        <Files entryId={entryId} folder={part.name} depth={depth + 1} now={now} onOpen={onOpen} />
      )}
    </>
  );
}

interface PartCellsProps extends Pick<DetailsProps, "now"> {
  part: DiskPart;
  onOpen: DetailsProps["onOpen"] | undefined;
  name: string;
  depth?: number;
  /** 名前の左に置くもの */
  children?: ReactNode;
}

function PartCells({ part, name, depth = 0, now, onOpen, children }: PartCellsProps) {
  const t = useT();
  return (
    <>
      <div className="disk-name" style={indent(depth)}>
        {children}
        {onOpen ? (
          <button
            type="button"
            className="disk-path"
            onClick={() => !isSelecting() && onOpen({ part: part.name })}
          >
            {name}
          </button>
        ) : (
          <span>{name}</span>
        )}
        {onOpen && part.editable && (
          <button
            type="button"
            className="disk-icon disk-edit"
            aria-label={t("disk.editLabel", { path: name })}
            title={t("disk.edit")}
            onClick={() => onOpen({ part: part.name }, "editor")}
          >
            <SquareArrowOutUpRight size={13} strokeWidth={1.8} aria-hidden />
          </button>
        )}
      </div>
      {part.modifiedAt !== null && <time>{formatTime(part.modifiedAt, now, t.language)}</time>}
      <span className="disk-bytes">{formatSize(part.bytes)}</span>
    </>
  );
}

function Rest({ count, depth }: { count: number; depth?: number }) {
  const t = useT();
  return count > 0 && <Note depth={depth}>{t("disk.partsMore", { count })}</Note>;
}

/** 内訳の中の、ファイルでない行。`depth` があれば、ツリーの名前の位置に揃える。 */
function Note({ depth, children }: { depth: number | undefined; children: ReactNode }) {
  const style = depth === undefined ? undefined : indent(depth);
  return (
    <li className="disk-note">
      <span style={style}>{children}</span>
    </li>
  );
}

const indent = (depth: number) => ({ paddingLeft: depth * 16 });

/** 文字を選択し終えて離したときは、押したことにしない。 */
export const isSelecting = () => Boolean(getSelection()?.toString());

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
