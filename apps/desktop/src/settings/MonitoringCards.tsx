import type { Info, Settings } from "../api";
import { formatRange } from "../common/format";
import { useT } from "../common/i18n";
import { appsOn, HARNESSES } from "../sessions/view";
import { Card, DraftInput, Row, Toggle } from "./fields";
import { ToolIcon } from "./ToolIcon";

interface Props {
  settings: Settings;
  info: Info;
  change: (patch: Partial<Settings>) => void;
}

/** 一覧に出す期間（時間） */
const RANGES = [6, 12, 24, 72, 168, 336, 720];

/** 監視するプロバイダーとアプリ、期間、異常とみなすしきい値。 */
export function MonitoringCards({ settings, info, change }: Props) {
  const t = useT();
  // 設定のファイルを直接書き換えたときの値も、選んだままにする。
  const ranges = [...new Set([...RANGES, settings.listedHours])].sort((a, b) => a - b);

  return (
    <>
      <Card title={t("settings.section.monitoring")}>
        <Toggle
          label={t("settings.enable")}
          note={t("settings.enableNote")}
          checked={settings.monitoring}
          onChange={(monitoring) => change({ monitoring })}
        />
        <Row label={t("settings.range")}>
          {(id) => (
            <select
              id={id}
              className="field"
              value={settings.listedHours}
              onChange={(event) => change({ listedHours: Number(event.target.value) })}
            >
              {ranges.map((hours) => (
                <option key={hours} value={hours}>
                  {formatRange(hours, t)}
                </option>
              ))}
            </select>
          )}
        </Row>
      </Card>

      <Card title={t("settings.section.providers")}>
        {HARNESSES.map(({ setting, harness, name }) => (
          <Toggle
            key={setting}
            label={name}
            icon={<ToolIcon name={name} icon={info.toolIcons[harness]} />}
            checked={settings[setting]}
            onChange={(checked) => change({ [setting]: checked })}
          />
        ))}
      </Card>

      <Card title={t("tool.app")}>
        {appsOn(info.platform).map(({ setting, origin, name }) => (
          <Toggle
            key={setting}
            label={name}
            icon={<ToolIcon name={name} icon={info.appIcons[origin]} />}
            checked={settings[setting]}
            onChange={(checked) => change({ [setting]: checked })}
          />
        ))}
      </Card>

      <Card title={t("settings.thresholds")}>
        <NumberInput
          label={t("settings.stalled")}
          note={t("settings.stalledNote")}
          unit={t("settings.minutes")}
          range={[1, 120]}
          value={settings.stalledMinutes}
          onChange={(stalledMinutes) => change({ stalledMinutes })}
        />
        <NumberInput
          label={t("settings.orphan")}
          note={t("settings.orphanNote")}
          unit={t("settings.seconds")}
          range={[5, 300]}
          value={settings.orphanSeconds}
          onChange={(orphanSeconds) => change({ orphanSeconds })}
        />
        <NumberInput
          label={t("settings.repeat")}
          note={t("settings.repeatNote")}
          unit={t("settings.minutes")}
          range={[1, 120]}
          value={settings.repeatMinutes}
          onChange={(repeatMinutes) => change({ repeatMinutes })}
        />
        <NumberInput
          label={t("settings.cpu")}
          note={t("settings.cpuNote")}
          unit="%"
          range={[1, 10_000]}
          value={settings.cpuWarning}
          onChange={(cpuWarning) => change({ cpuWarning })}
        />
        <NumberInput
          label={t("settings.memory")}
          note={t("settings.memoryNote")}
          unit="MB"
          range={[1, 1_048_576]}
          value={settings.memoryWarningMb}
          onChange={(memoryWarningMb) => change({ memoryWarningMb })}
        />
      </Card>
    </>
  );
}

interface NumberInputProps {
  label: string;
  note: string;
  unit: string;
  range: [number, number];
  value: number;
  onChange: (value: number) => void;
}

/** 打っている途中の値は保存せず、確定したときに範囲へ収めて保存する。 */
function NumberInput({ label, note, unit, range: [min, max], value, onChange }: NumberInputProps) {
  const commit = (text: string) => {
    const typed = Math.round(Number(text));
    if (!text.trim() || !Number.isFinite(typed)) return;
    const next = Math.min(max, Math.max(min, typed));
    if (next !== value) onChange(next);
  };
  return (
    <Row label={label} note={note}>
      {(id) => (
        <>
          <DraftInput
            id={id}
            className="field number"
            type="number"
            min={min}
            max={max}
            value={String(value)}
            commit={commit}
          />
          {unit}
        </>
      )}
    </Row>
  );
}
