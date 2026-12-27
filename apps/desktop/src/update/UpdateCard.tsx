import type { Settings, Update } from "../api";
import { formatTime } from "../common/format";
import { useT, type Translator } from "../common/i18n";
import { Card, Row, Toggle } from "../settings/fields";
import { useUpdate } from "./useUpdate";

interface Props {
  settings: Settings;
  change: (patch: Partial<Settings>) => void;
}

function describe({ offer, checkedAt }: Update, t: Translator) {
  if (offer !== null) return t("update.found", { version: offer });
  if (checkedAt === null) return null;
  return t("update.latest", { time: formatTime(checkedAt, Date.now(), t.language) });
}

export function UpdateCard({ settings, change }: Props) {
  const t = useT();
  const { update, check, install } = useUpdate();
  if (!update) return null;
  const isInstalling = update.progress !== null;
  return (
    <Card title={t("settings.section.update")}>
      <Row label={t("update.version", { version: update.version })} note={describe(update, t)}>
        {() =>
          update.isSupported &&
          (update.offer === null ? (
            <button
              type="button"
              className="btn"
              disabled={check.isPending}
              onClick={() => check.mutate()}
            >
              {t(check.isPending ? "update.checking" : "update.check")}
            </button>
          ) : (
            <button
              type="button"
              className="btn"
              disabled={isInstalling}
              onClick={() => install.mutate()}
            >
              {t(isInstalling ? "update.installing" : "update.install")}
            </button>
          ))
        }
      </Row>
      {update.isSupported && (
        <Toggle
          label={t("update.auto")}
          note={t("update.autoNote")}
          checked={settings.checkUpdates}
          onChange={(checkUpdates) => change({ checkUpdates })}
        />
      )}
    </Card>
  );
}
