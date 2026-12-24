import { useRef, type ReactNode } from "react";
import { useModal } from "./useModal";

interface Props {
  title: string;
  onClose: () => void;
  /** 処理の途中など、Esc や背景のクリックで閉じさせないとき */
  locked?: boolean;
  children: ReactNode;
}

export function Dialog({ title, onClose, locked = false, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  useModal(ref);

  return (
    <dialog
      ref={ref}
      className="dialog"
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        if (!locked) onClose();
      }}
      onClick={(event) => {
        if (event.target === ref.current && !locked) onClose();
      }}
    >
      <div>
        <h2>{title}</h2>
        {children}
      </div>
    </dialog>
  );
}
