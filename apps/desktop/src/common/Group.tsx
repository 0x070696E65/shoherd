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

/** 押すと中身を開閉する見出し。 */
export function Group({ label, count, open, onToggle, aside, children }: GroupProps) {
  return (
    <>
      <h2 className="group">
        <button type="button" className="group-toggle" aria-expanded={open} onClick={onToggle}>
          <ChevronDown size={14} aria-hidden />
          {label}
          <span>{count}</span>
          {aside}
        </button>
      </h2>
      <div hidden={!open}>{open && children}</div>
    </>
  );
}
