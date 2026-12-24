import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";

export interface Anchor {
  x: number;
  y: number;
  /** 下に収まらないときに、この高さより上に出す */
  top?: number;
  /** 右端を `x` に合わせる */
  alignRight?: boolean;
}

interface Props {
  label: string;
  anchor: Anchor;
  onClose: () => void;
  children: ReactNode;
}

const MARGIN = 6;

/** 画面の上に重ねるメニュー。外側を押すと閉じるだけで、下にあるものは押さない。 */
export function Menu({ label, anchor, onClose, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  // 長押しを離したときのクリックでは閉じない。
  const pressed = useRef(false);

  useEffect(() => {
    const menu = ref.current;
    if (!menu?.open) menu?.showModal();
  }, []);

  useLayoutEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    if (!menu.open) menu.showModal();
    const { offsetWidth: width, offsetHeight: height } = menu;
    const left = anchor.alignRight ? anchor.x - width : anchor.x;
    const fits = anchor.y + height + MARGIN <= innerHeight;
    const top = fits || anchor.top === undefined ? anchor.y : anchor.top - height;
    menu.style.left = `${Math.max(MARGIN, Math.min(left, innerWidth - width - MARGIN))}px`;
    menu.style.top = `${Math.max(MARGIN, Math.min(top, innerHeight - height - MARGIN))}px`;
  }, [anchor]);

  return (
    <dialog
      ref={ref}
      className="menu"
      aria-label={label}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onPointerDown={() => {
        pressed.current = true;
      }}
      onClick={(event) => {
        // キーボードで押したときは detail が 0 になる。
        if (event.detail && !pressed.current) {
          event.stopPropagation();
          return;
        }
        onClose();
      }}
    >
      {children}
    </dialog>
  );
}

interface ItemProps {
  onSelect: () => void;
  danger?: boolean;
  /** 選べない理由。あれば選べないようにする */
  blocked?: string;
  children: ReactNode;
}

export function MenuItem({ onSelect, danger, blocked, children }: ItemProps) {
  return (
    <button
      type="button"
      className={danger ? "menu-item danger" : "menu-item"}
      disabled={blocked !== undefined}
      onClick={onSelect}
    >
      {children}
      {blocked && <small>{blocked}</small>}
    </button>
  );
}
