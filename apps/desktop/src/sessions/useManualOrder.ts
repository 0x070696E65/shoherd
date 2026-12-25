import { useMemo } from "react";
import type { Session } from "../api";
import { isRecord, isStrings, useStored } from "../common/stored";
import { arrangeManual, mergeManualOrder, type Manual } from "./view";

/** 「手動」の順番。`shown` の間は、セッションの状態が変わるたびに順番を書き換えて保存する。 */
export function useManualOrder(sessions: Session[], shown: boolean) {
  const [order, setOrder] = useStored<string[]>("manualOrder", [], isStrings);
  const [marks, setMarks] = useStored("manualMarks", {}, isRecord);
  const saved = useMemo(() => ({ order, marks }), [order, marks]);
  const now = useMemo(() => arrangeManual(saved, sessions), [saved, sessions]);
  const save = (next: Manual) => {
    setOrder(next.order);
    setMarks(next.marks);
  };
  if (shown && now !== saved) save(now);

  /** 長押しで動かした結果を保存する。`all` は、絞り込む前に見えていた並び。 */
  const drop = (all: string[], visible: string[]) => {
    // 「手動」を見ていたなら、除外したものなども元の位置に残す。
    const rest = now.order.filter((id) => !all.includes(id));
    const base = shown ? now.order : [...all, ...rest];
    const next = { order: mergeManualOrder(base, visible), marks: now.marks };
    save(arrangeManual(next, sessions));
  };
  return { manual: now.order, drop };
}
