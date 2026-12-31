import { isApiError } from "../api";
import type { Translator } from "./i18n";

/** 失敗の理由を、画面に出す文にする。 */
export function describeError(error: unknown, t: Translator): string {
  if (!isApiError(error)) return String(error);
  switch (error.kind) {
    case "read-only":
      return t("app.readOnlyNote");
    case "not-found":
      return t("open.notFound");
    case "no-editor":
      return t("open.noEditor");
    case "misplaced":
      return t("update.misplaced");
    case "unauthorized":
      return t("update.unauthorized");
    case "blocked":
      return t(`block.${error.detail}`);
    case "sound":
    case "icon":
      return t(`${error.kind}.error.${error.detail}`);
    case "failed":
      return error.detail;
  }
}
