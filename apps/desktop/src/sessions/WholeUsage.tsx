import type { Footprint, Session, Snapshot } from "../api";
import { formatCpu, formatMemory } from "../common/format";
import { useT } from "../common/i18n";
import { Metric } from "./Metric";
import { totalUsage } from "./view";

/** 棒の高さの基準にする、いちばん小さい値。わずかな増減を大きく見せない。 */
const LEAST = { cpu: 25, gpu: 25, memory: 512 * 1024 * 1024 };

interface Props {
  /** 一覧に出している、監視中のセッション */
  sessions: Session[];
  machine: Snapshot["machine"];
  /** 直近の動き。絞り込んでいて `sessions` と合わないときは渡さない */
  recent?: Snapshot["recent"];
}

/** 監視中のセッションが使う、CPU、GPU、メモリの合計。 */
export function WholeUsage({ sessions, machine, recent }: Props) {
  const t = useT();
  const { cpu, gpu, memory, count } = totalUsage(sessions);
  if (!machine.cores || !machine.memory) return null;
  const percent = (rate: number) => (rate < 10 ? `${rate.toFixed(1)}%` : formatCpu(rate));
  return (
    <span className="group-usage">
      <span>{t("usage.cpu")}</span>
      <Bars kind="cpu" recent={recent} />
      <Metric
        kind="cpu"
        value={formatCpu(cpu)}
        tip={t("usage.wholeCpu", { count })}
        note={t("usage.wholeCpuNote", {
          cores: machine.cores,
          rate: percent(cpu / machine.cores),
        })}
      />
      {machine.hasGpu && (
        <>
          <span>{t("usage.gpu")}</span>
          <Bars kind="gpu" recent={recent} />
          <Metric
            kind="gpu"
            value={formatCpu(gpu)}
            tip={t("usage.wholeGpu", { count })}
            note={t("usage.wholeGpuNote")}
          />
        </>
      )}
      <span>{t("usage.memory")}</span>
      <Bars kind="memory" recent={recent} />
      <Metric
        kind="memory"
        value={formatMemory(memory)}
        tip={t("usage.wholeMemory", { count })}
        note={t("usage.wholeMemoryNote", {
          total: formatMemory(machine.memory),
          rate: percent((memory / machine.memory) * 100),
        })}
      />
    </span>
  );
}

/** 直近5分の動き。右端が今で、測っていなかった間は空ける。 */
function Bars({ kind, recent }: { kind: keyof Footprint; recent: Props["recent"] }) {
  const t = useT();
  if (!recent?.length) return null;
  const peak = Math.max(LEAST[kind], ...recent.map((one) => one?.[kind] ?? 0));
  return (
    <span className="usage-bars" title={t("usage.recent")} aria-hidden>
      {recent.map((one, index) => {
        const order = index;
        const height = one ? `${Math.max(12, (one[kind] / peak) * 100)}%` : 0;
        return <i key={order} style={{ height }} />;
      })}
    </span>
  );
}
