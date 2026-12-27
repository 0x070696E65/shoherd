import { useT } from "../common/i18n";
import { Tip } from "../common/Tip";

interface Props {
  kind: "cpu" | "memory";
  value: string;
  /** 吹き出しに出す、何の値かと補足 */
  tip: string;
  note: string;
}

/** CPU かメモリの使用量。どちらの値かは、単位と吹き出しで分かる。 */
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
