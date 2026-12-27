import { RotateCw } from "lucide-react";
import type { ReactNode } from "react";
import { useT } from "../common/i18n";
import { StatusIcon } from "./StatusIcon";

interface Props {
  note?: ReactNode;
  isBusy: boolean;
  onRenew: () => void;
  /** 元のツールで開く */
  onOpen: () => void;
  /** ほかのボタン */
  children?: ReactNode;
}

/** 行の下に開いた内容の、一番下の列。 */
export function DetailFoot({ note, isBusy, onRenew, onOpen, children }: Props) {
  const t = useT();
  return (
    <div className="detail-foot">
      <p>
        <span role="status">{note}</span>
        <button
          type="button"
          className="detail-refresh"
          aria-label={t("detail.refresh")}
          title={t("detail.refresh")}
          aria-busy={isBusy}
          disabled={isBusy}
          onClick={onRenew}
        >
          {isBusy ? <StatusIcon status="running" /> : <RotateCw size={13} aria-hidden />}
        </button>
      </p>
      {children}
      <button type="button" className="btn main" onClick={onOpen}>
        {t("detail.openSession")}
      </button>
    </div>
  );
}
