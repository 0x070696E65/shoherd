interface Props {
  name: string;
  icon?: string;
}

/** この PC に入っているアプリのアイコン。なければ頭文字で示す。 */
export function ToolIcon({ name, icon }: Props) {
  if (icon) return <img className="tool-icon" src={icon} alt="" />;
  return (
    <span className="tool-icon" aria-hidden>
      {name[0]}
    </span>
  );
}
