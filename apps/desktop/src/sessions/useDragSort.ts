import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
} from "react";
import { moveNextTo } from "./view";

/** 長押しとみなす時間（ミリ秒） */
const LIFT_DELAY: Record<string, number> = { touch: 300, mouse: 250 };
/** 持ち上げる前にこれ以上動いたら、スクロールか文字の選択とみなす */
const SLOP = 8;
/** 画面の端からこの範囲で、一覧をスクロールする */
const EDGE = 48;
/** 端にいる間、1秒に動かす量 */
const SCROLL_SPEED = 720;

interface Options {
  list: RefObject<HTMLElement | null>;
  ids: string[];
  grid: boolean;
  disabled: boolean;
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
  offsetX: number;
  offsetY: number;
  moved: boolean;
}

const itemsOf = (list: HTMLElement | null) =>
  [...(list?.querySelectorAll<HTMLElement>("[data-id]") ?? [])];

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
  const latest = useRef(options);
  useEffect(() => {
    latest.current = options;
  });
  const press = useRef<Press>(undefined);
  const drag = useRef<Drag>(undefined);
  const current = useRef<string[]>([]);
  const before = useRef(new Map<HTMLElement, DOMRect>());
  const suppressClick = useRef(false);

  /** 持ち上げた行を、一覧の中の位置にかかわらずポインターの下に置く。 */
  const follow = useCallback(() => {
    const moving = drag.current;
    if (!moving?.moved) return;
    const { item, x, y, offsetX, offsetY } = moving;
    item.style.transform = "none";
    const base = item.getBoundingClientRect();
    item.style.transform = `translate(${x - offsetX - base.left}px, ${y - offsetY - base.top}px)`;
  }, []);

  useLayoutEffect(() => {
    for (const [item, old] of before.current) {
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
    before.current.clear();
    follow();
  }, [order, follow]);

  const finish = useCallback((cancelled: boolean) => {
    clearTimeout(press.current?.timer);
    press.current = undefined;
    const done = drag.current;
    if (!done) return;
    drag.current = undefined;
    done.item.style.transform = "";
    document.body.classList.remove("dragging");
    setLifted(undefined);
    setOrder(undefined);
    // 離した直後のクリックで、元のツールを開かない。
    suppressClick.current = true;
    setTimeout(() => {
      suppressClick.current = false;
    });
    if (cancelled) return;
    if (done.moved) latest.current.onDrop(current.current);
    else if (done.type === "touch") latest.current.onHold(done.id, done.x, done.y);
  }, []);

  /** 持ち上げた行を、ポインターの下にある行の前か後ろへ入れる。 */
  const place = useCallback(() => {
    const moving = drag.current;
    if (!moving) return;
    const { x, y } = moving;
    const { list, grid } = latest.current;
    const over = itemsOf(list.current)
      .map((item) => ({ id: item.dataset.id, rect: restingRect(item) }))
      .find(({ rect }) => x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom);
    if (over?.id) {
      const { rect, id } = over;
      const after = grid ? x > rect.left + rect.width / 2 : y > rect.top + rect.height / 2;
      const next = moveNextTo(current.current, moving.id, id, after);
      if (next !== current.current) {
        before.current = new Map(
          itemsOf(list.current).map((item) => [item, item.getBoundingClientRect()]),
        );
        current.current = next;
        setOrder(next);
      }
    }
    follow();
  }, [follow]);

  /** ポインターが画面の端にある間は、止まっていてもスクロールを続ける。 */
  const scroll = useCallback(() => {
    // 持ち上げた行が下にはみ出すとページが伸びるので、元の高さまでで止める。
    const bottom = document.documentElement.scrollHeight - innerHeight;
    let last = performance.now();
    const step = (now: number) => {
      const moving = drag.current;
      if (!moving) return;
      const direction = moving.y < EDGE ? -1 : moving.y > innerHeight - EDGE ? 1 : 0;
      if (moving.moved && direction) {
        const distance = (direction * SCROLL_SPEED * Math.min(now - last, 50)) / 1000;
        scrollTo(0, Math.min(scrollY + distance, bottom));
        place();
      }
      last = now;
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  }, [place]);

  useEffect(() => {
    const move = (event: PointerEvent) => {
      const pressed = press.current;
      if (pressed && Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) > SLOP) {
        clearTimeout(pressed.timer);
        press.current = undefined;
      }
      const moving = drag.current;
      if (!moving || event.pointerId !== moving.pointerId) return;
      const distance = Math.hypot(event.clientX - moving.x, event.clientY - moving.y);
      if (!moving.moved && distance < 6) return;
      moving.moved = true;
      moving.x = event.clientX;
      moving.y = event.clientY;
      getSelection()?.removeAllRanges();
      place();
    };
    const up = (event: PointerEvent) => {
      const active = drag.current ?? press.current;
      if (active?.pointerId === event.pointerId) finish(event.type === "pointercancel");
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape" && drag.current) {
        event.stopImmediatePropagation();
        finish(true);
      }
    };
    const keepStill = (event: TouchEvent) => {
      if (drag.current) event.preventDefault();
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("pointercancel", up);
    addEventListener("keydown", key, true);
    addEventListener("touchmove", keepStill, { passive: false });
    return () => {
      finish(true);
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("pointercancel", up);
      removeEventListener("keydown", key, true);
      removeEventListener("touchmove", keepStill);
    };
  }, [finish, place]);

  const onPointerDown = (event: ReactPointerEvent) => {
    const target = event.target as Element;
    const item = target.closest<HTMLElement>("[data-id]");
    if (!item?.dataset.id || options.disabled || !event.isPrimary || event.button !== 0) return;
    // macOS では Control を押しながらのクリックがメニューを開く操作になる。
    if (event.ctrlKey) return;
    if (target.closest(".ws-wrap, .session-more, .session-mark")) return;
    clearTimeout(press.current?.timer);
    const { pointerId, pointerType: type, clientX: x, clientY: y } = event;
    const pressed: Press = { id: item.dataset.id, type, pointerId, x, y };
    pressed.timer = setTimeout(() => {
      press.current = undefined;
      const rect = item.getBoundingClientRect();
      const [offsetX, offsetY] = [x - rect.left, y - rect.top];
      drag.current = { ...pressed, item, offsetX, offsetY, moved: false };
      current.current = latest.current.ids;
      setOrder(latest.current.ids);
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

  return { order, lifted, onPointerDown, onClickCapture };
}
