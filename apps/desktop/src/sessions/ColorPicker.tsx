import type { MarkColor } from "../api";
import { useT } from "../common/i18n";

const COLORS: MarkColor[] = ["red", "orange", "yellow", "green", "blue", "purple", "gray"];

interface Props {
  value: MarkColor | null;
  onSelect: (color: MarkColor | null) => void;
}

/** メニューの中に並べる、行に付ける色。 */
export function ColorPicker({ value, onSelect }: Props) {
  const t = useT();
  return (
    <div
      className="colors"
      role="group"
      aria-label={t("color.label")}
      // 続けて別の色も試せるよう、選んでもメニューを閉じない。
      onClick={(event) => event.stopPropagation()}
    >
      {(["none", ...COLORS] as const).map((color) => {
        const name = t(`color.${color}`);
        return (
          <button
            key={color}
            type="button"
            className={`color ${color}`}
            aria-label={name}
            aria-pressed={(value ?? "none") === color}
            title={name}
            onClick={() => onSelect(color === "none" ? null : color)}
          />
        );
      })}
    </div>
  );
}
