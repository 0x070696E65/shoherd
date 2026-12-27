import { ArrowUpRight, Globe } from "lucide-react";
import icon from "../../app-icon.svg";
import { api, type Link } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { useUpdate } from "../update/useUpdate";
import { BrandIcon } from "./BrandIcon";
import { Libraries } from "./Libraries";

const ACCOUNT = "@hobbydevelop";

export function AboutCard() {
  const t = useT();
  const toast = useToast();
  const { update } = useUpdate();
  const open = (link: Link) => () =>
    api
      .openLink(link)
      .catch((error: unknown) => toast(t("open.failed", { reason: describeError(error, t) })));
  // 公式サイトとプライバシーポリシーは、ページができたら `Link` に加えてつなぐ。
  return (
    <div className="about">
      <div className="about-sign">
        <img src={icon} width={124} height={124} alt="" />
        <h2>ShoHerd</h2>
        <p>{update?.version}</p>
        <div className="about-links">
          <button type="button" disabled>
            <Globe size={16} strokeWidth={1.7} aria-hidden />
            {t("about.site")} <small>{t("about.soon")}</small>
          </button>
          <button type="button" onClick={open("github")}>
            <BrandIcon name="github" size={16} />
            GitHub
          </button>
          <button type="button" aria-label={`${t("about.x")} ${ACCOUNT}`} onClick={open("x")}>
            <BrandIcon name="x" size={14} />
            {ACCOUNT}
          </button>
        </div>
      </div>
      <div className="card-rows">
        <button type="button" className="link-row" disabled>
          {t("about.privacy")}
          <span>{t("about.soon")}</span>
        </button>
        <button type="button" className="link-row" onClick={open("license")}>
          {t("about.license")}
          <span>MIT License</span>
          <ArrowUpRight size={14} strokeWidth={1.7} aria-hidden />
        </button>
        <Libraries />
      </div>
    </div>
  );
}
