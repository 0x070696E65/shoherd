import type { ReactNode } from "react";
import { showModal } from "./modal";

interface Props {
  title: string;
  onClose: () => void;
  /** 処理の途中など、Esc や背景のクリックで閉じさせないとき */
  locked?: boolean;
  children: ReactNode;
}

export function Dialog({ title, onClose, locked = false, children }: Props) {
  return (
    <dialog
      ref={showModal}
      className="dialog"
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        if (!locked) onClose();
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget && !locked) onClose();
      }}
    >
      <div>
        <h2>{title}</h2>
        {children}
      </div>
    </dialog>
  );
}
