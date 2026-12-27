import { ChevronDown } from "lucide-react";
import type { ReactNode } from "react";

interface GroupProps {
  label: string;
  count: ReactNode;
  open: boolean;
  onToggle: () => void;
  aside?: ReactNode;
  children: ReactNode;
}

/** 1つの面に置いた一覧。見出しを押すと中身を開閉する。 */
export function Group({ label, count, open, onToggle, aside, children }: GroupProps) {
  return (
    <div className="surface">
      <h2 className="group">
        <button type="button" className="group-toggle" aria-expanded={open} onClick={onToggle}>
          <ChevronDown size={14} aria-hidden />
          {label}
          <span>{count}</span>
          {aside}
        </button>
      </h2>
      <div hidden={!open}>{open && children}</div>
    </div>
  );
}
