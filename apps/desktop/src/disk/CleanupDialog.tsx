import { useState } from "react";
import { api, type CleanupPlan } from "../api";
import { Dialog } from "../common/Dialog";
import { describeError } from "../common/errors";
import { formatSize } from "../common/format";
import { useT } from "../common/i18n";
import { useOnOpen } from "../common/request";
import { useToast } from "../common/toast";

interface Props {
  /** 移す対象を調べる */
  prepare: () => Promise<CleanupPlan>;
  /** 対象の名前。調べ終わるまで `plan` はない */
  target: (plan?: CleanupPlan) => string;
  mono?: boolean;
  /** 移すとどうなるか */
  note: string;
  /** ゴミ箱に入らず、元に戻せない */
  permanent?: boolean;
  onClose: () => void;
  onDone: () => void;
}

export function CleanupDialog({ prepare, target, mono, note, permanent, onClose, onDone }: Props) {
  const t = useT();
  const toast = useToast();
  const [working, setWorking] = useState(false);
  const fail = (error: unknown) => toast(t("cleanup.failed", { reason: describeError(error, t) }));

  // 件数と容量は計測した後に変わるので、開いた時点で調べ直す。
  const plan = useOnOpen(prepare, (error) => {
    fail(error);
    onClose();
  });

  const confirm = async (planId: number) => {
    setWorking(true);
    try {
      const { aborted, moved, failed, skipped } = await api.cleanup(planId);
      if (aborted) toast(t("cleanup.aborted"));
      else if (permanent && failed) toast(t("cleanup.deleteFailed"));
      else if (failed || skipped) toast(t("cleanup.partial", { moved, failed, skipped }));
      else toast(t(permanent ? "cleanup.deleted" : "cleanup.done", { count: moved }));
    } catch (error) {
      fail(error);
    }
    onClose();
    onDone();
  };

  return (
    <Dialog title={t("cleanup.title")} onClose={onClose} locked={working}>
      <dl>
        <dt>{t("cleanup.target")}</dt>
        <dd className={mono ? "mono" : undefined}>{target(plan)}</dd>
        <dt>{t("cleanup.size")}</dt>
        <dd>{plan ? formatSize(plan.bytes) : t("common.loading")}</dd>
      </dl>
      {plan?.inUse.map(([reason, count]) => (
        <p key={reason}>{t(`cleanup.inUse.${reason}`, { count })}</p>
      ))}
      {plan?.count !== 0 && <p className="note">{note}</p>}
      {plan?.count === 0 && !plan.inUse.length && <p className="note">{t("cleanup.nothing")}</p>}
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
