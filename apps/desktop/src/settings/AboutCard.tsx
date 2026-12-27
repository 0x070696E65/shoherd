import { ExternalLink } from "lucide-react";
import { api, type Link } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { Card } from "./fields";
import { Libraries } from "./Libraries";

interface Row {
  name: string;
  value: string;
  /** まだページがなければ `null` */
  link: Link | null;
}

export function AboutCard() {
  const t = useT();
  const toast = useToast();
  const rows: Row[] = [
    { name: "GitHub", value: "hukusuke1007/shoherd", link: "github" },
    { name: t("about.x"), value: "@hobbydevelop", link: "x" },
    // ページができたら、`Link` に加えてつなぐ。
    { name: t("about.privacy"), value: t("about.soon"), link: null },
    { name: t("about.license"), value: "MIT License", link: "license" },
  ];
  const open = (link: Link) =>
    api
      .openLink(link)
      .catch((error: unknown) => toast(t("open.failed", { reason: describeError(error, t) })));
  return (
    <Card title={t("settings.section.about")}>
      {rows.map(({ name, value, link }) => (
        <button
          key={name}
          type="button"
          className="link-row"
          disabled={link === null}
          onClick={() => link && open(link)}
        >
          {name}
          <span>{value}</span>
          {link && <ExternalLink size={13} strokeWidth={1.7} aria-hidden />}
        </button>
      ))}
      <Libraries />
    </Card>
  );
}
