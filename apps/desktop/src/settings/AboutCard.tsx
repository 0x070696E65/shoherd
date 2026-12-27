import { ExternalLink } from "lucide-react";
import type { ReactNode } from "react";
import { api, type Link } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { BrandIcon } from "./BrandIcon";
import { Card } from "./fields";
import { Libraries } from "./Libraries";

interface Row {
  name: string;
  value: string;
  /** 値の左に出すロゴ */
  logo?: ReactNode;
  /** まだページがなければ `null` */
  link: Link | null;
}

export function AboutCard() {
  const t = useT();
  const toast = useToast();
  const rows: Row[] = [
    // ページができたら、`Link` に加えてつなぐ。
    { name: t("about.site"), value: t("about.soon"), link: null },
    {
      name: "GitHub",
      value: "hukusuke1007/shoherd",
      logo: <BrandIcon name="github" size={15} />,
      link: "github",
    },
    {
      name: t("about.x"),
      value: "@hobbydevelop",
      logo: <BrandIcon name="x" size={13} />,
      link: "x",
    },
    { name: t("about.privacy"), value: t("about.soon"), link: null },
    { name: t("about.license"), value: "MIT License", link: "license" },
  ];
  const open = (link: Link) =>
    api
      .openLink(link)
      .catch((error: unknown) => toast(t("open.failed", { reason: describeError(error, t) })));
  return (
    <Card title={t("settings.section.about")}>
      {rows.map(({ name, value, logo, link }) => (
        <button
          key={name}
          type="button"
          className="link-row"
          disabled={link === null}
          onClick={() => link && open(link)}
        >
          {name}
          <span>
            {logo}
            {value}
          </span>
          {link && <ExternalLink size={13} strokeWidth={1.7} aria-hidden />}
        </button>
      ))}
      <Libraries />
    </Card>
  );
}
