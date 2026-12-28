import { useEffect, useEffectEvent } from "react";

/** トレイのメニューから開いた結果。成功なら `error` は `null` */
export interface Opened {
  id: string;
  error: unknown;
}

/** Rust 側からの知らせ。 */
type Notice =
  /** メニューの「設定」が選ばれた */
  | { type: "open-settings" }
  /** メニューの「アップデートを確認」が選ばれた */
  | { type: "check-update" }
  | { type: "session-opened"; detail: Opened }
  /** 更新して開き直した。`detail` は、今の版 */
  | { type: "updated"; detail: string }
  /** メニューから頼んだ更新ができなかった。`detail` は、その理由 */
  | { type: "update-failed"; detail: unknown };

declare global {
  interface Window {
    /** 届いて、まだ読んでいないもの。画面が動き始める前から、Rust 側が足す */
    notices?: Notice[];
  }
  interface WindowEventMap {
    notice: Event;
  }
}

/** Rust 側からの知らせを、届いた順に1回ずつ受け取る。動き始める前に届いていたものも読む。 */
export function useNotices(listener: (notice: Notice) => void) {
  const onNotice = useEffectEvent(listener);
  useEffect(() => {
    const read = () => window.notices?.splice(0).forEach((notice) => onNotice(notice));
    read();
    addEventListener("notice", read);
    return () => removeEventListener("notice", read);
  }, []);
}
