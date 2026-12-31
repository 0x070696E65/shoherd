import { ChevronDown } from "lucide-react";
import { useId, type ReactNode } from "react";
import { ToolIcon } from "../common/ToolIcon";

interface Props {
  name: string;
  icon: string | undefined;
  /** 名前の下に出す、今の状態 */
  state: ReactNode;
  /** 開閉せずに押せるもの */
  actions: ReactNode;
  /** 閉じていても出すもの */
  below?: ReactNode;
  isOpen: boolean;
  onToggle: () => void;
  /** 開いたときの中身。なければ開閉できない */
  children: ReactNode;
}

/** 押すと中身を開閉する、ツールの行。 */
export function FoldRow({ name, icon, state, actions, below, isOpen, onToggle, children }: Props) {
  const details = useId();
  return (
    <div className="provider">
      <div className="provider-head">
        <button
          type="button"
          className="provider-toggle"
          aria-expanded={isOpen}
          aria-controls={details}
          disabled={!children}
          onClick={onToggle}
        >
          <ToolIcon name={name} icon={icon} />
          <span>
            <span className="setting-label">{name}</span>
            {state}
          </span>
        </button>
        {actions}
        <ChevronDown className="provider-mark" size={16} aria-hidden />
      </div>
      {below}
      {isOpen && children && (
        <div className="provider-details" id={details}>
          {children}
        </div>
      )}
    </div>
  );
}
