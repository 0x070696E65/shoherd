import { Activity } from "react";
import type { Session } from "../api";
import { useT } from "../common/i18n";
import { oneOf, useStored } from "../common/stored";
import { ContextPanel } from "./ContextPanel";
import { NetworkPanel } from "./NetworkPanel";
import { StoragePanel } from "./StoragePanel";

const TABS = ["context", "network", "storage"] as const;
type Tab = (typeof TABS)[number];

export interface DetailProps {
  session: Session;
  takenAt: number;
  home: string | null;
  /** 一覧に出している期間 */
  range: string;
  /** 監視を止めている */
  paused: boolean;
  onOpen: (session: Session) => void;
}

/** 行の下に開く内容。次に開く行でも、最後に選んだタブから見せる。 */
export function SessionDetail(props: DetailProps) {
  const t = useT();
  const [tab, setTab] = useStored<Tab>("detail", "context", oneOf(TABS));
  const title = props.session.title ?? t("session.untitled");
  return (
    <section className="session-detail" aria-label={t("detail.show", { title })}>
      <p className="detail-title">{title}</p>
      <div className="detail-body">
        <div className="detail-tabs" role="group" aria-label={t("detail.tabs")}>
          {TABS.map((value) => (
            <button
              key={value}
              type="button"
              aria-pressed={tab === value}
              onClick={() => setTab(value)}
            >
              {t(`detail.${value}`)}
            </button>
          ))}
        </div>
        {/* 隠した方は読み直さず、開いた項目は残す。 */}
        <Activity mode={tab === "context" ? "visible" : "hidden"}>
          <ContextPanel {...props} />
        </Activity>
        <Activity mode={tab === "network" ? "visible" : "hidden"}>
          <NetworkPanel {...props} />
        </Activity>
        <Activity mode={tab === "storage" ? "visible" : "hidden"}>
          <StoragePanel {...props} />
        </Activity>
      </div>
    </section>
  );
}
