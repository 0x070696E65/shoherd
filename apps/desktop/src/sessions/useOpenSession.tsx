import { useState } from "react";
import { api, isApiError, type Session, type Snapshot } from "../api";
import { Dialog } from "../common/Dialog";
import { shortenHome } from "../common/format";
import { useT } from "../common/i18n";
import { useEventListener } from "../effects/useEventListener";

/** トレイのメニューから開いた結果。成功なら `error` は `null` */
interface Opened {
  id: string;
  error: unknown;
}

declare global {
  interface WindowEventMap {
    "session-opened": CustomEvent<Opened>;
  }
}

/** 元のツールを開く。開けなければ案内を出す。 */
export function useOpenSession(refresh: () => Promise<Snapshot | undefined>, home: string | null) {
  const [unopened, setUnopened] = useState<{ session: Session; isUnknown: boolean }>();

  const finish = (session: Session | undefined, error: unknown) => {
    if (session && error) {
      setUnopened({ session, isUnknown: isApiError(error) && error.kind === "not-found" });
    }
  };

  const open = async (session: Session) => {
    const error = await api.openSession(session.id).then(
      () => null,
      (reason: unknown) => reason,
    );
    finish(session, error);
    // 確認済みになったので、点を消す。
    await refresh();
  };

  // トレイからは Rust 側が開き、結果だけを知らせる。画面が隠れていると手元の一覧は古い。
  const onOpened = async ({ id, error }: Opened) => {
    const sessions = (await refresh())?.sessions ?? [];
    finish(
      sessions.find((one) => one.id === id),
      error,
    );
  };
  useEventListener("session-opened", ({ detail }) => void onOpened(detail));

  const guide = unopened && (
    <Unopened {...unopened} home={home} onClose={() => setUnopened(undefined)} />
  );
  return { open: (session: Session) => void open(session), guide };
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
