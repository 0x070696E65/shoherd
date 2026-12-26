import { useCallback, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { flushSync } from "react-dom";
import { useEventListener } from "../effects/useEventListener";
import { moveNextTo } from "./view";

/** 長押しとみなす時間（ミリ秒） */
const LIFT_DELAY: Record<string, number> = { touch: 300, mouse: 250 };
/** 持ち上げる前にこれ以上動いたら、スクロールか文字の選択とみなす */
const SLOP = 8;
/** 一覧の端からこの範囲で、一覧をスクロールする */
const EDGE = 48;
/** 端にいる間、1秒に動かす量 */
const SCROLL_SPEED = 720;

interface Options {
  grid: boolean;
  disabled: boolean;
  /** 動かした並びを、離した後に見せる並びに揃える */
  arrange: (ids: string[]) => string[];
  onDrop: (ids: string[]) => void;
  /** 動かさずに離した（タッチのみ） */
  onHold: (id: string, x: number, y: number) => void;
}

interface Press {
  id: string;
  type: string;
  pointerId: number;
  x: number;
  y: number;
  timer?: ReturnType<typeof setTimeout>;
}

interface Drag extends Press {
  item: HTMLElement;
  /** 並べ替えられない行。長押しのメニューだけを使う */
  fixed: boolean;
  offsetX: number;
  offsetY: number;
  moved: boolean;
}

/** 並べ替えられる行 */
const SORTABLE = ".sortable > [data-id]";

const itemsOf = (list: HTMLElement | null) => [
  ...(list?.querySelectorAll<HTMLElement>(SORTABLE) ?? []),
];

/** 動いている途中でも、止まった後の位置を返す。途中の位置で判定すると、離した場所とずれる。 */
function restingRect(item: HTMLElement): DOMRect {
  const parent = (item.offsetParent ?? document.body).getBoundingClientRect();
  return new DOMRect(
    parent.left + item.offsetLeft,
    parent.top + item.offsetTop,
    item.offsetWidth,
    item.offsetHeight,
  );
}

/** 長押しで行を持ち上げ、好きな位置へ動かす。 */
export function useDragSort(options: Options) {
  const [order, setOrder] = useState<string[]>();
  const [lifted, setLifted] = useState<string>();
  const list = useRef<HTMLElement>(null);
  const press = useRef<Press>(undefined);
  const drag = useRef<Drag>(undefined);
  const current = useRef<string[]>([]);
  const suppressClick = useRef(false);

  /** 持ち上げた行を、一覧の中の位置にかかわらずポインターの下に置く。 */
  const follow = () => {
    const moving = drag.current;
    if (!moving?.moved) return;
    const { item, x, y, offsetX, offsetY } = moving;
    item.style.transform = "none";
    const base = item.getBoundingClientRect();
    item.style.transform = `translate(${x - offsetX - base.left}px, ${y - offsetY - base.top}px)`;
  };

  /** 並びを変え、持ち上げた行に押しのけられた行を、元の位置から滑らせる。 */
  const reorder = (next: string[]) => {
    const before = itemsOf(list.current).map(
      (item) => [item, item.getBoundingClientRect()] as const,
    );
    current.current = next;
    flushSync(() => setOrder(next));
    for (const [item, old] of before) {
      if (item === drag.current?.item) continue;
      const now = item.getBoundingClientRect();
      const [dx, dy] = [old.left - now.left, old.top - now.top];
      if (dx || dy) {
        item.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], {
          duration: 180,
          easing: "ease-out",
        });
      }
    }
  };

  /** 長押しと移動をやめ、元の見た目に戻す。持ち上げていた行があれば返す。 */
  const release = useCallback(() => {
    clearTimeout(press.current?.timer);
    press.current = undefined;
    const done = drag.current;
    if (!done) return undefined;
    drag.current = undefined;
    done.item.style.transform = "";
    document.body.classList.remove("dragging");
    setLifted(undefined);
    setOrder(undefined);
    // 離した直後のクリックで、行を開閉しない。
    suppressClick.current = true;
    setTimeout(() => {
      suppressClick.current = false;
    });
    return done;
  }, []);

  // 移動の途中で一覧が消えたら、そこでやめる。
  const ref = useCallback(
    (element: HTMLElement | null) => {
      list.current = element;
      return () => {
        release();
        list.current = null;
      };
    },
    [release],
  );

  const drop = (cancelled: boolean) => {
    const done = release();
    if (!done || cancelled) return;
    if (done.moved) options.onDrop(current.current);
    else if (done.type === "touch") options.onHold(done.id, done.x, done.y);
  };

  /** 持ち上げた行を、ポインターの下にある行の前か後ろへ入れる。 */
  const place = () => {
    const moving = drag.current;
    if (!moving) return;
    const { x, y } = moving;
    const over = itemsOf(list.current)
      .map((item) => ({ id: item.dataset.id, rect: restingRect(item) }))
      .find(({ rect }) => x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom);
    if (over?.id) {
      const { rect, id } = over;
      const after = options.grid ? x > rect.left + rect.width / 2 : y > rect.top + rect.height / 2;
      const next = options.arrange(moveNextTo(current.current, moving.id, id, after));
      if (next.some((item, index) => item !== current.current[index])) reorder(next);
    }
    follow();
  };

  /** ポインターが一覧の端にある間は、止まっていてもスクロールを続ける。 */
  const scroll = () => {
    const area = list.current;
    if (!area) return;
    let last = performance.now();
    const step = (now: number) => {
      const moving = drag.current;
      if (!moving) return;
      const { top, bottom } = area.getBoundingClientRect();
      const direction = moving.y < top + EDGE ? -1 : moving.y > bottom - EDGE ? 1 : 0;
      if (moving.moved && direction) {
        area.scrollTop += (direction * SCROLL_SPEED * Math.min(now - last, 50)) / 1000;
        place();
      }
      last = now;
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  };

  useEventListener("pointermove", (event) => {
    const pressed = press.current;
    if (pressed && Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) > SLOP) {
      clearTimeout(pressed.timer);
      press.current = undefined;
    }
    const moving = drag.current;
    if (!moving || moving.fixed || event.pointerId !== moving.pointerId) return;
    const distance = Math.hypot(event.clientX - moving.x, event.clientY - moving.y);
    if (!moving.moved && distance < 6) return;
    moving.moved = true;
    moving.x = event.clientX;
    moving.y = event.clientY;
    getSelection()?.removeAllRanges();
    place();
  });
  const isHeldBy = (event: PointerEvent) =>
    (drag.current ?? press.current)?.pointerId === event.pointerId;
  useEventListener("pointerup", (event) => {
    if (isHeldBy(event)) drop(false);
  });
  useEventListener("pointercancel", (event) => {
    if (isHeldBy(event)) drop(true);
  });
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || !drag.current) return;
    event.stopImmediatePropagation();
    drop(true);
  };
  useEventListener("keydown", onKeyDown, { capture: true });
  const keepStill = (event: TouchEvent) => {
    if (drag.current) event.preventDefault();
  };
  useEventListener("touchmove", keepStill, { passive: false });

  const onPointerDown = (event: ReactPointerEvent) => {
    const target = event.target as Element;
    const item = target.closest<HTMLElement>("[data-id]");
    if (!item?.dataset.id || options.disabled || !event.isPrimary || event.button !== 0) return;
    // macOS では Control を押しながらのクリックがメニューを開く操作になる。
    if (event.ctrlKey) return;
    if (target.closest(".ws-wrap, .source-open, .session-more, .session-chevron")) return;
    clearTimeout(press.current?.timer);
    const { pointerId, pointerType: type, clientX: x, clientY: y } = event;
    const fixed = !item.matches(SORTABLE);
    if (fixed && type !== "touch") return;
    const pressed: Press = { id: item.dataset.id, type, pointerId, x, y };
    pressed.timer = setTimeout(() => {
      press.current = undefined;
      const rect = item.getBoundingClientRect();
      const [offsetX, offsetY] = [x - rect.left, y - rect.top];
      drag.current = { ...pressed, item, fixed, offsetX, offsetY, moved: false };
      current.current = itemsOf(list.current).map(({ dataset }) => dataset.id ?? "");
      setOrder(current.current);
      setLifted(pressed.id);
      document.body.classList.add("dragging");
      getSelection()?.removeAllRanges();
      scroll();
    }, LIFT_DELAY[type] ?? 280);
    press.current = pressed;
  };

  const onClickCapture = (event: { stopPropagation: () => void; preventDefault: () => void }) => {
    if (!suppressClick.current) return;
    event.stopPropagation();
    event.preventDefault();
  };

  return { list, order, lifted, ref, onPointerDown, onClickCapture };
}
