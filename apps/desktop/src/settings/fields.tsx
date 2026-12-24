import { useId, type ReactNode } from "react";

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
