import type { Harness, Info } from "../api";
import { PROVIDER_NAMES } from "./providers";

interface Props {
  harness: Harness;
  icons: Info["toolIcons"];
}

/** この PC に入っているアプリのアイコン。なければ頭文字で示す。 */
export function ToolIcon({ harness, icons }: Props) {
  const icon = icons[harness];
  if (icon) return <img className="tool-icon" src={icon} alt="" />;
  return (
    <span className="tool-icon" aria-hidden>
      {PROVIDER_NAMES[harness][0]}
    </span>
  );
}
