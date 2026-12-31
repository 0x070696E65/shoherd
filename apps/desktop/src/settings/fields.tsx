import { useId, useState, type ReactNode } from "react";
import { isEnter } from "../common/keys";

interface CardProps {
  title: string;
  /** 見出しの右に出すもの */
  aside?: ReactNode;
  children: ReactNode;
}

/** 見出しと、項目を1行ずつ並べた箱。 */
export function Card({ title, aside, children }: CardProps) {
  return (
    <div className="card">
      <div className="card-head">
        <h2>{title}</h2>
        {aside}
      </div>
      <div className="card-rows">{children}</div>
    </div>
  );
}

interface RowProps {
  label: string;
  /** 名前の左に出すもの */
  icon?: ReactNode;
  note?: ReactNode;
  children: (id: string) => ReactNode;
}

export function Row({ label, icon, note, children }: RowProps) {
  const id = useId();
  return (
    <div className="setting-row">
      <div className="setting-name">
        {icon}
        <div>
          <label className="setting-label" htmlFor={id}>
            {label}
          </label>
          {note && <div className="setting-note">{note}</div>}
        </div>
      </div>
      <div className="setting-control">{children(id)}</div>
    </div>
  );
}

interface ToggleProps extends Omit<RowProps, "children"> {
  checked: boolean;
  onChange: (checked: boolean) => void;
  children?: ReactNode;
}

export function Toggle({ checked, onChange, children, ...row }: ToggleProps) {
  return (
    <Row {...row}>
      {(id) => (
        <>
          {children}
          <input
            id={id}
            className="switch"
            type="checkbox"
            role="switch"
            checked={checked}
            onChange={(event) => onChange(event.target.checked)}
          />
        </>
      )}
    </Row>
  );
}

interface DraftProps extends Omit<React.ComponentProps<"input">, "value"> {
  value: string;
  /** 確定した文字列を保存する */
  commit: (text: string) => void;
}

export function DraftInput({ value, commit, ...rest }: DraftProps) {
  // 打っている間だけ持つ。確定したら、保存されている値を見せる。
  const [draft, setDraft] = useState<string>();
  return (
    <input
      {...rest}
      value={draft ?? value}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => {
        if (draft !== undefined) commit(draft);
        setDraft(undefined);
      }}
      onKeyDown={(event) => {
        if (isEnter(event)) event.currentTarget.blur();
      }}
    />
  );
}
