import { useEffect, useState } from "react";
import { api, type CleanupPlan, type DiskEntry, type DiskView } from "../api";
import { Dialog } from "../common/Dialog";
import { describeError } from "../common/errors";
import { formatSize } from "../common/format";
import { useT, type Key } from "../common/i18n";
import { useToast } from "../common/toast";

interface Props {
  view: DiskView;
  entry: DiskEntry;
  shorten: (path: string) => string;
  onClose: () => void;
  onDone: () => void;
}

export function CleanupDialog({ view, entry, shorten, onClose, onDone }: Props) {
  const t = useT();
  const toast = useToast();
  const [plan, setPlan] = useState<CleanupPlan>();
  const [working, setWorking] = useState(false);
  const fail = (error: unknown) => toast(t("cleanup.failed", { reason: describeError(error, t) }));

  // 件数と容量は計測した後に変わるので、開いた時点で調べ直す。
  useEffect(() => {
    let current = true;
    api.planCleanup(view, entry.id).then(
      (next) => {
        if (current) setPlan(next);
      },
      (error) => {
        if (!current) return;
        fail(error);
        onClose();
      },
    );
    return () => {
      current = false;
    };
    // 開いたときに1回だけ調べる。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, entry.id]);

  const confirm = async (planId: number) => {
    setWorking(true);
    try {
      const { aborted, moved, failed, skipped } = await api.cleanup(planId);
      if (aborted) toast(t("cleanup.aborted"));
      else if (failed || skipped) toast(t("cleanup.partial", { moved, failed, skipped }));
      else toast(t("cleanup.done", { count: moved }));
    } catch (error) {
      fail(error);
    }
    onClose();
    onDone();
  };

  const path = shorten(entry.location);
  return (
    <Dialog title={t("cleanup.title")} onClose={onClose} locked={working}>
      <dl>
        <dt>{t("cleanup.target")}</dt>
        <dd className="mono">
          {entry.kind === "history"
            ? t("cleanup.historyTarget", { path, count: plan?.count ?? entry.count })
            : path}
        </dd>
        <dt>{t("cleanup.size")}</dt>
        <dd>{plan ? formatSize(plan.bytes) : t("common.loading")}</dd>
      </dl>
      {plan?.inUse.map(([reason, count]) => (
        <p key={reason}>{t(`cleanup.inUse.${reason}`, { count })}</p>
      ))}
      {plan?.changed && <p role="alert">{t("cleanup.changed")}</p>}
      <p className="note">
        {plan?.count === 0 ? t("cleanup.nothing") : t(noteKey(entry))}
      </p>
      <div className="dialog-actions">
        <button type="button" className="btn" autoFocus disabled={working} onClick={onClose}>
          {t("common.cancel")}
        </button>
        <button
          type="button"
          className="btn danger-fill"
          disabled={!plan?.count || working}
          onClick={() => plan && confirm(plan.planId)}
        >
          {t(working ? "cleanup.working" : "cleanup.confirm")}
        </button>
      </div>
    </Dialog>
  );
}

function noteKey(entry: DiskEntry): Key {
  if (entry.kind === "history") return "cleanup.historyNote";
  if (entry.kind !== "memory") return "cleanup.fileNote";
  return entry.source === "codex" ? "cleanup.codexMemoryNote" : "cleanup.memoryNote";
}
