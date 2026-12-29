import type { Info, Settings } from "../api";
import { useT } from "../common/i18n";
import { RangeSelect } from "../common/RangeSelect";
import { AppCard } from "./AppCard";
import { Card, DraftInput, Row, Toggle } from "./fields";
import { ProviderCard } from "./ProviderCard";

interface Props {
  settings: Settings;
  info: Info;
  /** この項目を開いているか */
  isShown: boolean;
  change: (patch: Partial<Settings>) => void;
}

/** 監視するプロバイダーとアプリ、期間、異常とみなすしきい値。 */
export function MonitoringCards({ settings, info, isShown, change }: Props) {
  const t = useT();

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
          {(id) => <RangeSelect className="field" {...{ id, settings, change }} />}
        </Row>
      </Card>

      <ProviderCard {...{ settings, info, isShown, change }} />

      <AppCard {...{ settings, info, isShown, change }} />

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
        {info.platform === "macos" && (
          <NumberInput
            label={t("settings.gpu")}
            note={t("settings.gpuNote")}
            unit="%"
            range={[1, 100]}
            value={settings.gpuWarning}
            onChange={(gpuWarning) => change({ gpuWarning })}
          />
        )}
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
