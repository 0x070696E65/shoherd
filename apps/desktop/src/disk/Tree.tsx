import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { ChevronRight, SquareArrowOutUpRight } from "lucide-react";
import { useState, type ReactNode } from "react";
import type { DiskFolder, DiskPart, OpenWith } from "../api";
import { Bone } from "../common/Bone";
import { describeError } from "../common/errors";
import { formatSize, formatTime } from "../common/format";
import { useT } from "../common/i18n";

/** `name` は一覧の中での場所。フォルダは `/` で終わる */
export type OpenPart = (name: string, target?: OpenWith) => void;

/** フォルダの中を、開いた所だけ調べて見せる一覧。 */
export interface Tree {
  /** 何の一覧かを表す名前。変わると、開いている所を調べ直す */
  id: (string | number)[];
  /** `folder` の中の1段分 */
  load: (folder: string) => Promise<DiskFolder>;
  now: number;
  onOpen: OpenPart;
}

interface FilesProps {
  tree: Tree;
  /** 一覧の中での場所。直下なら空で、ほかは `/` で終わる */
  folder: string;
  depth: number;
}

/** フォルダの中の1段分。 */
export function Files({ tree, folder, depth }: FilesProps) {
  const t = useT();
  const { data, error } = useQuery({
    queryKey: ["disk-folder", ...tree.id, folder],
    queryFn: () => tree.load(folder),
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
          tree={tree}
          part={{ ...part, name: folder + part.name }}
          name={part.name}
          depth={depth}
        />
      ))}
      <Rest count={data.count - data.parts.length} depth={depth} />
    </>
  );
}

interface FileProps extends Omit<FilesProps, "folder"> {
  part: DiskPart;
  /** 見せる名前 */
  name: string;
}

export function File({ tree, part, name, depth }: FileProps) {
  const [isOpen, setIsOpen] = useState(false);
  const isFolder = part.name.endsWith("/");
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
        <PartCells part={part} name={name} depth={depth} now={tree.now} onOpen={tree.onOpen}>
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
      {isOpen && <Files tree={tree} folder={part.name} depth={depth + 1} />}
    </>
  );
}

interface PartCellsProps {
  part: DiskPart;
  now: number;
  onOpen: OpenPart | undefined;
  name: string;
  depth?: number;
  /** 名前の左に置くもの */
  children?: ReactNode;
}

export function PartCells({ part, name, depth = 0, now, onOpen, children }: PartCellsProps) {
  const t = useT();
  return (
    <>
      <div className="disk-name" style={indent(depth)}>
        {children}
        {onOpen ? (
          <button
            type="button"
            className="disk-path"
            onClick={() => !isSelecting() && onOpen(part.name)}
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
            onClick={() => onOpen(part.name, "editor")}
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

export function Rest({ count, depth }: { count: number; depth?: number }) {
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
