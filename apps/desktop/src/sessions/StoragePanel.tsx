import { memo, useMemo } from "react";
import { api, type DiskPart } from "../api";
import { Bone } from "../common/Bone";
import { Divided } from "../common/Divided";
import { describeError } from "../common/errors";
import { formatSize, shortenHome } from "../common/format";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { File, Rest, type Tree } from "../disk/Tree";
import { DetailFoot } from "./DetailFoot";
import type { DetailProps } from "./SessionDetail";
import { useReading } from "./useReading";

/** 仮の行の、名前の長さ（px） */
const LENGTHS = [220, 150, 280, 190, 240];

/** セッションで、エージェントが作ったファイルとフォルダ。 */
export function StoragePanel({ session, home, paused, onOpen }: DetailProps) {
  const t = useT();
  const { data, error, isBusy, renew } = useReading(
    ["session-files", session.id],
    paused,
    async (last?: { mark: string }) => {
      const next = await api.sessionFiles(session.id, last?.mark);
      return next && { ...next, readAt: Date.now() };
    },
  );
  if (!data && !error) return <Skeleton />;
  const reading = error ? undefined : data;
  const counted = reading && t("context.count", { count: reading.count });
  const note = error
    ? t("detail.failed", { reason: describeError(error, t) })
    : reading && counted && <Divided items={[counted, formatSize(reading.bytes)]} />;
  return (
    <>
      {reading &&
        (reading.count > 0 ? (
          <Made
            id={session.id}
            mark={reading.mark}
            parts={reading.parts}
            count={reading.count}
            readAt={reading.readAt}
            cwd={session.cwd}
            home={home}
          />
        ) : (
          <p className="network-empty">{t("detail.noFiles")}</p>
        ))}
      <DetailFoot note={note} isBusy={isBusy} onRenew={renew} onOpen={() => onOpen(session)} />
    </>
  );
}

interface MadeProps {
  id: string;
  mark: string;
  parts: DiskPart[];
  count: number;
  readAt: number;
  cwd: string | null;
  home: string | null;
}

/** 数が多いので、一覧の更新のたびには描き直さない。 */
const Made = memo(function Made({ id, mark, parts, count, readAt, cwd, home }: MadeProps) {
  const t = useT();
  const toast = useToast();
  const tree = useMemo<Tree>(
    () => ({
      id: [id, mark],
      load: (folder) => api.sessionFolder(id, folder),
      now: readAt,
      onOpen: (path, target = "files") => {
        const failed = (reason: unknown) =>
          toast(t("open.failed", { reason: describeError(reason, t) }));
        api.openSessionFile(id, path, target).catch(failed);
      },
    }),
    [id, mark, readAt, t, toast],
  );
  // 作業フォルダの中のものは、そこからの場所で見せる。
  const shorten = (path: string) =>
    cwd && path.startsWith(`${cwd}/`) ? path.slice(cwd.length + 1) : shortenHome(path, home);
  return (
    <div className="disk-details detail-files">
      <ul className="disk-tree">
        {parts.map((part) => (
          <File key={part.name} tree={tree} part={part} name={shorten(part.name)} depth={0} />
        ))}
        <Rest count={count - parts.length} depth={0} />
      </ul>
    </div>
  );
});

function Skeleton() {
  const t = useT();
  return (
    <div
      className="disk-details detail-files skeleton"
      role="status"
      aria-label={t("detail.loadingFiles")}
    >
      <ul className="disk-tree">
        {LENGTHS.map((length) => (
          <li key={length}>
            <div className="disk-name">
              <span className="disk-twig" />
              <Bone width={`min(${length}px, 100%)`} />
            </div>
            <Bone width="70px" />
            <Bone width="40px" />
          </li>
        ))}
      </ul>
    </div>
  );
}
