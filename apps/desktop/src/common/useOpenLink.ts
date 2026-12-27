import { api, type Link } from "../api";
import { describeError } from "./errors";
import { useT } from "./i18n";
import { useToast } from "./toast";

/** 押したら、ブラウザで開く。 */
export function useOpenLink() {
  const t = useT();
  const toast = useToast();
  return (link: Link) => () =>
    api
      .openLink(link)
      .catch((error: unknown) => toast(t("open.failed", { reason: describeError(error, t) })));
}
