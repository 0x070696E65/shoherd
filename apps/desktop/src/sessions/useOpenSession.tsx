import { useCallback, useEffect, useState } from "react";
import { api, isApiError, type Session, type Snapshot } from "../api";
import { Dialog } from "../common/Dialog";
import { shortenHome } from "../common/format";
import { useT } from "../common/i18n";
import { isRecord, useStored } from "../common/stored";

/** トレイのメニューから開いた結果。成功なら `error` は `null` */
interface Opened {
  id: string;
  error: unknown;
}

/** 元のツールを開く。開いた完了は確認済みにし、開けなければ案内を出す。 */
export function useOpenSession(
  snapshot: Snapshot | undefined,
  refresh: () => Promise<Snapshot | undefined>,
  home: string | null,
) {
  const [seen, setSeen] = useStored<Record<string, number>>("seen", {}, isRecord);
  const [unopened, setUnopened] = useState<{ session: Session; isUnknown: boolean }>();

  // 元のツールへ移れない行も、案内を見たら確認済みにする。ほかに印を消す方法がない。
  const finish = useCallback(
    (session: Session, sessions: Session[], error: unknown) => {
      if (error) {
        setUnopened({ session, isUnknown: isApiError(error) && error.kind === "not-found" });
      }
      const { id, finishedAt } = session;
      if (finishedAt === null) return;
      // 一覧から消えたセッションの印は、ため込まない。
      const listed = new Set(sessions.map((one) => one.id));
      setSeen((last) => {
        const kept = Object.entries(last).filter(([one]) => listed.has(one));
        return { ...Object.fromEntries(kept), [id]: finishedAt };
      });
    },
    [setSeen],
  );

  const open = (session: Session) =>
    api.openSession(session.id).then(
      () => finish(session, snapshot?.sessions ?? [], null),
      (error) => finish(session, snapshot?.sessions ?? [], error),
    );

  // トレイからは Rust 側が開き、結果だけを知らせる。画面が隠れていると手元の一覧は古い。
  useEffect(() => {
    const onOpened = async (event: Event) => {
      const { id, error } = (event as CustomEvent<Opened>).detail;
      const sessions = (await refresh())?.sessions ?? [];
      const session = sessions.find((one) => one.id === id);
      if (session) finish(session, sessions, error);
    };
    addEventListener("session-opened", onOpened);
    return () => removeEventListener("session-opened", onOpened);
  }, [refresh, finish]);

  const guide = unopened && (
    <Unopened {...unopened} home={home} onClose={() => setUnopened(undefined)} />
  );
  return { seen, open, guide };
}

interface UnopenedProps {
  session: Session;
  isUnknown: boolean;
  home: string | null;
  onClose: () => void;
}

function Unopened({ session, isUnknown, home, onClose }: UnopenedProps) {
  const t = useT();
  return (
    <Dialog title={t(isUnknown ? "open.unknownTitle" : "open.failedTitle")} onClose={onClose}>
      <p>{t("open.unknownNote")}</p>
      <dl>
        <dt>{t("kill.path")}</dt>
        <dd className="mono">
          {session.cwd ? shortenHome(session.cwd, home) : t("row.noWorkspace")}
        </dd>
        <dt>{t("open.sessionId")}</dt>
        <dd className="mono">{session.sessionId}</dd>
      </dl>
      <div className="dialog-actions">
        <button type="button" className="btn" autoFocus onClick={onClose}>
          {t("common.close")}
        </button>
      </div>
    </Dialog>
  );
}
