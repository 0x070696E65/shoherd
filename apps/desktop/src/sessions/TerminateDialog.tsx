import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { api, type Session, type Target } from "../api";
import { Dialog } from "../common/Dialog";
import { describeError } from "../common/errors";
import { formatCpu, formatMemory, shortenHome } from "../common/format";
import { useT } from "../common/i18n";
import { useOnOpen } from "../common/request";
import { useToast } from "../common/toast";
import { placeName, sourceName } from "./text";

interface Props {
  session: Session;
  home: string | null;
  onClose: () => void;
  onDone: () => void;
}

export function TerminateDialog({ session, home, onClose, onDone }: Props) {
  const t = useT();
  const toast = useToast();
  const [remaining, setRemaining] = useState<{ targets: Target[]; denied: number }>();
  const [phase, setPhase] = useState<"ask" | "working" | "remaining">("ask");
  const title = session.title ?? t("session.untitled");
  const { id } = session;
  const actions = useRef<HTMLDivElement>(null);

  // 一覧の表示は最大2秒前のもの。対象は、開いた時点のプロセスから決め直す。
  const found = useOnOpen(
    () => api.terminateTargets(id),
    (error) => {
      toast(t("kill.refused", { reason: describeError(error, t) }));
      onClose();
    },
  );
  const targets = remaining?.targets ?? found;

  const terminate = async (force: boolean) => {
    // 押したボタンは無効になる。フォーカスがダイアログの外へ出ないようにする。
    flushSync(() => setPhase("working"));
    actions.current?.focus();
    try {
      const result = await api.terminate(id, force);
      if (result.kind === "remaining") {
        flushSync(() => {
          setRemaining(result);
          setPhase("remaining");
        });
        actions.current?.querySelector<HTMLElement>(".cancel")?.focus();
        return;
      }
      toast(result.kind === "ended" ? t("kill.done", { title }) : t("kill.unconfirmed"));
    } catch (error) {
      toast(t("kill.refused", { reason: describeError(error, t) }));
    }
    onClose();
    onDone();
  };

  const { pid, children, cpu, gpu, memory } = session.process;
  return (
    <Dialog title={t("kill.title")} onClose={onClose} locked={phase === "working"}>
      <p>
        {placeName(session, t)} / {title} ({sourceName(session)})
      </p>
      <dl>
        <dt>{t("kill.pid")}</dt>
        <dd>
          {pid === null
            ? t("kill.pidChildren", { count: children })
            : t("kill.pidValue", { pid: String(pid), count: children })}
        </dd>
        <dt>{t("kill.status")}</dt>
        <dd>{t(`status.${session.status}`)}</dd>
        {cpu !== null && memory !== null && (
          <>
            <dt>{t("usage.cpu")}</dt>
            <dd>{formatCpu(cpu)}</dd>
            {gpu >= 1 && (
              <>
                <dt>{t("usage.gpu")}</dt>
                <dd>{formatCpu(gpu)}</dd>
              </>
            )}
            <dt>{t("usage.memory")}</dt>
            <dd>{formatMemory(memory)}</dd>
          </>
        )}
        {session.cwd && (
          <>
            <dt>{t("kill.path")}</dt>
            <dd className="mono">{shortenHome(session.cwd, home)}</dd>
          </>
        )}
        <dt>{t("kill.targets")}</dt>
        <dd>
          <ul className="targets mono">
            {targets?.map((target) => (
              <li key={target.pid} title={target.command}>
                {target.pid} {target.command}
              </li>
            ))}
          </ul>
        </dd>
      </dl>
      {phase === "remaining" ? (
        <p role="alert">
          {t("kill.remaining", { count: targets?.length ?? 0 })}{" "}
          {remaining?.denied ? t("kill.denied", { count: remaining.denied }) : null}{" "}
          {t("kill.forceNote")}
        </p>
      ) : (
        <p className="note">{t("kill.note")}</p>
      )}
      <div className="dialog-actions" ref={actions} tabIndex={phase === "working" ? -1 : undefined}>
        {/* 「終了する」を続けて押しても強制終了にならないよう、離れた場所に出す。 */}
        {phase === "remaining" && (
          <button
            type="button"
            className="btn danger-fill apart"
            disabled={!targets?.length}
            onClick={() => terminate(true)}
          >
            {t("kill.force")}
          </button>
        )}
        <button
          type="button"
          className="btn cancel"
          autoFocus
          disabled={phase === "working"}
          onClick={onClose}
        >
          {t("common.cancel")}
        </button>
        <button
          type="button"
          className="btn danger-fill"
          disabled={!targets?.length || phase !== "ask"}
          onClick={() => terminate(false)}
        >
          {t(phase === "working" ? "kill.working" : "kill.confirm")}
        </button>
      </div>
    </Dialog>
  );
}
