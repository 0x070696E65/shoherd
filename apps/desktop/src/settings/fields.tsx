import { useId, useState, type ReactNode } from "react";

/** 見出しと、項目を1行ずつ並べた箱。 */
export function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="card">
      <h2>{title}</h2>
      <div className="card-rows">{children}</div>
    </div>
  );
}

interface RowProps {
  label: string;
  note?: ReactNode;
  children: (id: string) => ReactNode;
}

export function Row({ label, note, children }: RowProps) {
  const id = useId();
  return (
    <div className="setting-row">
      <div>
        <label className="setting-label" htmlFor={id}>
          {label}
        </label>
        {note && <div className="setting-note">{note}</div>}
      </div>
      <div className="setting-control">{children(id)}</div>
    </div>
  );
}

interface ToggleProps {
  label: string;
  note?: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  children?: ReactNode;
}

export function Toggle({ label, note, checked, onChange, children }: ToggleProps) {
  return (
    <Row label={label} note={note}>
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
        if (event.key === "Enter" && !event.nativeEvent.isComposing) event.currentTarget.blur();
      }}
    />
  );
}
