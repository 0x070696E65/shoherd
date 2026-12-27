import type { Settings } from "../api";
import { formatRange } from "./format";
import { useT } from "./i18n";

/** 一覧に出す期間（時間） */
const RANGES = [6, 12, 24, 72, 168, 336, 720];

interface Props {
  id?: string;
  className: string;
  settings: Settings;
  change: (patch: Partial<Settings>) => void;
  /** 「直近24時間」のように、いつまでの期間かも書く。見出しがない所で使う */
  latest?: boolean;
}

/** 一覧に出す期間を選ぶ。 */
export function RangeSelect({ id, className, settings, change, latest }: Props) {
  const t = useT();
  const { listedHours } = settings;
  // 設定のファイルを直接書き換えたときの値も、選んだままにする。
  const ranges = [...new Set([...RANGES, listedHours])].sort((a, b) => a - b);
  return (
    <select
      id={id}
      className={className}
      aria-label={latest ? t("settings.range") : undefined}
      value={listedHours}
      onChange={(event) => change({ listedHours: Number(event.target.value) })}
    >
      {ranges.map((hours) => {
        const range = formatRange(hours, t);
        return (
          <option key={hours} value={hours}>
            {latest ? t("range.latest", { range }) : range}
          </option>
        );
      })}
    </select>
  );
}
