import { useEffect, useLayoutEffect, useRef, useState, type ComponentProps } from "react";
import { createPortal } from "react-dom";

const DELAY = 150;
const MARGIN = 8;

interface Props extends ComponentProps<"span"> {
  title: string;
  note?: string;
}

/** ポインターを合わせると、何を表すものかを吹き出しで見せる。 */
export function Tip({ title, note, children, ...rest }: Props) {
  const target = useRef<HTMLSpanElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [shown, setShown] = useState(false);
  const hide = () => {
    clearTimeout(timer.current);
    setShown(false);
  };
  useEffect(() => () => clearTimeout(timer.current), []);

  return (
    <span
      {...rest}
      ref={target}
      onPointerEnter={(event) => {
        // 指で触れたときは、離した後も残ってしまう。
        if (event.pointerType !== "mouse") return;
        timer.current = setTimeout(() => setShown(true), DELAY);
      }}
      onPointerLeave={hide}
      onPointerDown={hide}
    >
      {children}
      {shown && createPortal(<Bubble {...{ target, title, note, hide }} />, document.body)}
    </span>
  );
}

interface BubbleProps {
  target: React.RefObject<HTMLElement | null>;
  title: string;
  note?: string;
  hide: () => void;
}

function Bubble({ target, title, note, hide }: BubbleProps) {
  const bubble = useRef<HTMLDivElement>(null);

  // 中身が2秒ごとに変わると大きさも変わるので、描画のたびに置き直す。
  useLayoutEffect(() => {
    const at = target.current?.getBoundingClientRect();
    const own = bubble.current;
    if (!at || !own) return;
    const { offsetWidth: width, offsetHeight: height } = own;
    const left = at.left + at.width / 2 - width / 2;
    const below = at.bottom + MARGIN;
    const top = below + height + MARGIN <= innerHeight ? below : at.top - MARGIN - height;
    own.style.left = `${Math.max(MARGIN, Math.min(left, innerWidth - width - MARGIN))}px`;
    own.style.top = `${top}px`;
  });
  useEffect(() => {
    addEventListener("scroll", hide, true);
    return () => removeEventListener("scroll", hide, true);
    // 閉じるだけなので、作り直されても付け替えない。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <div ref={bubble} className="tip" role="tooltip">
      <strong>{title}</strong>
      {note && <span>{note}</span>}
    </div>
  );
}
