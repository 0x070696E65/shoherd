import { useT } from "../common/i18n";
import { Tip } from "../common/Tip";

interface Props {
  kind: "cpu" | "gpu" | "memory";
  value: string;
  /** 吹き出しに出す、何の値かと補足 */
  tip: string;
  note: string;
}

/** CPU、GPU、メモリの使用量。どの値かは、並ぶ順と吹き出しで分かる。 */
export function Metric({ kind, value, tip, note }: Props) {
  const t = useT();
  return (
    <Tip
      className={`metric ${kind}`}
      role="img"
      aria-label={`${t(`usage.${kind}`)} ${value}`}
      title={tip}
      note={note}
    >
      {value}
    </Tip>
  );
}
