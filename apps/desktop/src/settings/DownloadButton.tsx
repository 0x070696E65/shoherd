import { ArrowUpRight } from "lucide-react";
import type { Link } from "../api";
import { useT } from "../common/i18n";
import { useOpenLink } from "../common/useOpenLink";

/** 入っていないツールの、公式のページを開く。 */
export function DownloadButton({ link, name }: { link: Link; name: string }) {
  const t = useT();
  const open = useOpenLink();
  return (
    <button
      type="button"
      className="btn download"
      aria-label={t("settings.downloadOf", { name })}
      onClick={open(link)}
    >
      {t("settings.download")}
      <ArrowUpRight size={13} aria-hidden />
    </button>
  );
}
