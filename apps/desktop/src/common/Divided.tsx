import type { Text } from "./format";

interface Props {
  items: Text;
  /** 折り返さず、収まらない分を「…」にする所で使う */
  oneLine?: boolean;
}

/** 短い文を、細い縦線で区切って並べる。 */
export function Divided({ items, oneLine = false }: Props) {
  const all = [items].flat();
  if (all.length < 2) return all[0];
  return (
    <span className={oneLine ? "divided-line" : "divided"}>
      {/* 間の空白は、コピーしたときと読み上げるときに、続いた語に見えないようにする。 */}
      {all.flatMap((item, index) => {
        const order = index + 1;
        return [index > 0 && " ", <span key={order}>{item}</span>];
      })}
    </span>
  );
}
