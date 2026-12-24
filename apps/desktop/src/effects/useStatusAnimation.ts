import { useLayoutEffect, useRef, type RefObject } from "react";
import type { Session, Status } from "../api";

interface Seen {
  status: Status;
  top: number;
  left: number;
}

/** 状態が変わって位置が動いた行を、元の位置から滑らせる。完了した行は一度だけ強調する。 */
export function useStatusAnimation(
  list: RefObject<HTMLElement | null>,
  sessions: Session[],
  paused: boolean,
) {
  const last = useRef(new Map<string, Seen>());

  useLayoutEffect(() => {
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const next = new Map<string, Seen>();
    for (const session of sessions) {
      const item = list.current?.querySelector<HTMLElement>(
        `[data-id="${CSS.escape(session.id)}"]`,
      );
      // 閉じたカテゴリの中では位置がない。
      if (!item?.offsetParent) continue;
      const now = { status: session.status, top: item.offsetTop, left: item.offsetLeft };
      next.set(session.id, now);
      const old = last.current.get(session.id);
      if (!old || old.status === now.status || paused || reduced) continue;

      if (now.status === "completed") {
        item.classList.add("flash");
        item.addEventListener("animationend", () => item.classList.remove("flash"), { once: true });
      }
      const [dx, dy] = [old.left - now.left, old.top - now.top];
      if (dx || dy) {
        item.classList.add("moving");
        const slide = [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }];
        item
          .animate(slide, { duration: 600, easing: "cubic-bezier(.2,.8,.2,1)" })
          .finished.catch(() => {})
          .finally(() => item.classList.remove("moving"));
      }
    }
    last.current = next;
  });
}
