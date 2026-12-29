import { api, type Info, type Settings, type SoundPreset } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { Creator } from "./Creator";
import { Card, Row, Toggle } from "./fields";

interface Props {
  settings: Settings;
  info: Info;
  /** この項目を開いているか */
  isShown: boolean;
  change: (patch: Partial<Settings>) => void;
}

const PRESETS: SoundPreset[] = ["xylophone", "bell", "fanfare"];

export function SoundCard({ settings, info, isShown, change }: Props) {
  const t = useT();
  const toast = useToast();
  const fail = (error: unknown) => toast(t("sound.failed", { reason: describeError(error, t) }));
  const { completionSound, soundPreset, useCustomSound, customSound } = settings;
  const choose = (value: string) => {
    if (value === "custom") return change({ useCustomSound: true });
    const preset = PRESETS.find((one) => one === value) ?? null;
    change({ useCustomSound: false, soundPreset: preset });
  };

  return (
    <Card title={t("settings.section.sound")}>
      <Toggle
        label={t("settings.sound")}
        note={t("settings.soundNote")}
        checked={completionSound}
        onChange={(checked) => change({ completionSound: checked })}
      />
      <Row label={t("sound.choice")}>
        {(id) => (
          <>
            <button type="button" className="btn" onClick={() => api.previewSound().catch(fail)}>
              {t("settings.preview")}
            </button>
            <select
              id={id}
              className="field"
              value={
                useCustomSound && customSound !== null ? "custom" : (soundPreset ?? "standard")
              }
              onChange={(event) => choose(event.target.value)}
            >
              <option value="standard">{t("sound.standard")}</option>
              {PRESETS.map((preset) => (
                <option key={preset} value={preset}>
                  {t(`sound.${preset}`)}
                </option>
              ))}
              {customSound !== null && <option value="custom">{customSound}</option>}
            </select>
          </>
        )}
      </Row>
      <Creator
        kind="sound"
        icons={info.toolIcons}
        isShown={isShown}
        saved={settings.soundMaker}
        onSelect={(soundMaker) => change({ soundMaker })}
        create={async (maker, request) => {
          const created = await api.createSound(maker, request);
          // 鳴らせなくても、作った音は使える。
          await api.previewCreatedSound().catch(fail);
          return created;
        }}
        adopt={api.adoptSound}
        onAdopt={(name) => change({ customSound: name, useCustomSound: true })}
        fail={fail}
      >
        {() => (
          <button
            type="button"
            className="btn"
            onClick={() => api.previewCreatedSound().catch(fail)}
          >
            {t("sound.again")}
          </button>
        )}
      </Creator>
    </Card>
  );
}
