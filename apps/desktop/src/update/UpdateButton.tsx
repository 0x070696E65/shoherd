import { CircleArrowUp } from "lucide-react";
import { useT } from "../common/i18n";
import { useUpdate } from "./useUpdate";

/** 新しい版があるときだけ、ヘッダーに出す。 */
export function UpdateButton() {
  const t = useT();
  const { update, install } = useUpdate();
  if (!update || update.offer === null) return null;
  const { offer, progress } = update;
  const label =
    progress === null
      ? t("update.install")
      : t("update.progress", { percent: `${Math.round(progress)}%` });
  return (
    <button
      type="button"
      className="app-update"
      aria-label={label}
      title={t("update.found", { version: offer })}
      disabled={progress !== null}
      onClick={() => install.mutate()}
    >
      <CircleArrowUp size={14} strokeWidth={2} aria-hidden />
      <span>{label}</span>
    </button>
  );
}
