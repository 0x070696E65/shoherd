import { useRef, useState, type ComponentProps, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useEventListener } from "../effects/useEventListener";

const DELAY = 150;
const MARGIN = 8;

interface Props extends ComponentProps<"span"> {
  title: string;
  note?: string;
  /** 1行に収まらない内容 */
  body?: ReactNode;
}

/** ポインターを合わせると、何を表すものかを吹き出しで見せる。 */
export function Tip({ title, note, body, children, ...rest }: Props) {
  const target = useRef<HTMLSpanElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [shown, setShown] = useState(false);
  const hide = () => {
    clearTimeout(timer.current);
    setShown(false);
  };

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
      {shown && createPortal(<Bubble {...{ target, title, note, body, hide }} />, document.body)}
    </span>
  );
}

interface BubbleProps extends Pick<Props, "title" | "note" | "body"> {
  target: React.RefObject<HTMLElement | null>;
  hide: () => void;
}

function Bubble({ target, title, note, body, hide }: BubbleProps) {
  useEventListener("scroll", hide, { capture: true });

  const place = (own: HTMLDivElement) => {
    const at = target.current?.getBoundingClientRect();
    if (!at) return;
    const { offsetWidth: width, offsetHeight: height } = own;
    const left = at.left + at.width / 2 - width / 2;
    const below = at.bottom + MARGIN;
    const top = below + height + MARGIN <= innerHeight ? below : at.top - MARGIN - height;
    own.style.left = `${Math.max(MARGIN, Math.min(left, innerWidth - width - MARGIN))}px`;
    own.style.top = `${Math.max(MARGIN, top)}px`;
  };
  // 中身は、開いた後に届くことも、2秒ごとに変わることもある。大きさが変わるたびに置き直す。
  const follow = (own: HTMLDivElement) => {
    place(own);
    const observer = new ResizeObserver(() => place(own));
    observer.observe(own);
    return () => observer.disconnect();
  };

  return (
    <div ref={follow} className={body ? "tip wide" : "tip"} role="tooltip">
      <strong>{title}</strong>
      {note && <span>{note}</span>}
      {body}
    </div>
  );
}
