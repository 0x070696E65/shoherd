import { useCallback, useState } from "react";
import { api, isApiError, type Session, type Snapshot } from "../api";
import { Dialog } from "../common/Dialog";
import { shortenHome } from "../common/format";
import { useT } from "../common/i18n";
import type { Opened } from "../effects/useNotices";
import { placeName } from "./text";

/** 元のツールを開く。開けなければ案内を出す。 */
export function useOpenSession(refresh: () => Promise<Snapshot | undefined>, home: string | null) {
  const [unopened, setUnopened] = useState<Unopened>();

  const open = useCallback(
    (session: Session) => {
      const run = async () => {
        const error = await api.openSession(session.id).then(
          () => null,
          (reason: unknown) => reason,
        );
        if (error) setUnopened(guideTo(session, error));
        // 確認済みになったので、点を消す。
        await refresh();
      };
      void run();
    },
    [refresh],
  );

  // トレイからは Rust 側が開き、結果だけを知らせる。画面が隠れていると手元の一覧は古い。
  const onOpened = async ({ id, error }: Opened) => {
    const session = (await refresh())?.sessions.find((one) => one.id === id);
    if (session && error) setUnopened(guideTo(session, error));
  };

  const guide = unopened && (
    <Guide {...unopened} home={home} onClose={() => setUnopened(undefined)} />
  );
  return { open, onOpened, guide };
}

interface Unopened {
  session: Session;
  isUnknown: boolean;
}

const guideTo = (session: Session, error: unknown): Unopened => ({
  session,
  isUnknown: isApiError(error) && error.kind === "not-found",
});

interface GuideProps extends Unopened {
  home: string | null;
  onClose: () => void;
}

function Guide({ session, isUnknown, home, onClose }: GuideProps) {
  const t = useT();
  return (
    <Dialog title={t(isUnknown ? "open.unknownTitle" : "open.failedTitle")} onClose={onClose}>
      <p>{t("open.unknownNote")}</p>
      <dl>
        <dt>{t("kill.path")}</dt>
        <dd className="mono">
          {session.cwd ? shortenHome(session.cwd, home) : placeName(session, t)}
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
