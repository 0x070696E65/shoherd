import { ChevronDown } from "lucide-react";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { showModal } from "./modal";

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
  // 長押しを離したときのクリックでは、指の下にある項目を選ばず、閉じもしない。
  const pressed = useRef(false);

  const open = useCallback(
    (menu: HTMLDialogElement) => {
      // マウスで開いたときは、キーを押すまで、フォーカスの枠を出さない。
      menu.toggleAttribute("data-quiet", !document.activeElement?.matches(":focus-visible"));
      const close = showModal(menu);
      const { offsetWidth: width, offsetHeight: height } = menu;
      const left = anchor.alignRight ? anchor.x - width : anchor.x;
      const fits = anchor.y + height + MARGIN <= innerHeight;
      const top = fits || anchor.top === undefined ? anchor.y : anchor.top - height;
      menu.style.left = `${Math.max(MARGIN, Math.min(left, innerWidth - width - MARGIN))}px`;
      menu.style.top = `${Math.max(MARGIN, Math.min(top, innerHeight - height - MARGIN))}px`;
      return close;
    },
    [anchor],
  );

  return (
    <dialog
      ref={open}
      className="menu"
      aria-label={label}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onKeyDown={(event) => event.currentTarget.removeAttribute("data-quiet")}
      onPointerDown={() => {
        pressed.current = true;
      }}
      onClickCapture={(event) => {
        // キーボードで押したときは detail が 0 になる。
        if (event.detail && !pressed.current) event.stopPropagation();
      }}
      onClick={onClose}
    >
      {children}
    </dialog>
  );
}

interface ButtonProps extends Pick<Props, "label" | "children"> {
  id?: string;
  className: string;
  /** 今の値。読み上げに使う */
  value: string;
  /** ボタンに出すもの */
  face: ReactNode;
}

/** 今の値を示し、押すと下に選択肢を出すボタン。 */
export function MenuButton({ label, value, face, children, ...button }: ButtonProps) {
  const [anchor, setAnchor] = useState<Anchor>();
  return (
    <>
      <button
        {...button}
        type="button"
        aria-haspopup="dialog"
        aria-label={`${label}: ${value}`}
        onClick={(event) => {
          const { right, bottom, top } = event.currentTarget.getBoundingClientRect();
          setAnchor({ x: right, y: bottom + 6, top: top - 6, alignRight: true });
        }}
      >
        {face}
        <ChevronDown size={13} aria-hidden />
      </button>
      {anchor && (
        <Menu label={label} anchor={anchor} onClose={() => setAnchor(undefined)}>
          {children}
        </Menu>
      )}
    </>
  );
}

interface ItemProps {
  onSelect: () => void;
  danger?: boolean;
  children: ReactNode;
}

export function MenuItem({ onSelect, danger, children }: ItemProps) {
  return (
    <button type="button" className={danger ? "menu-item danger" : "menu-item"} onClick={onSelect}>
      {children}
    </button>
  );
}
