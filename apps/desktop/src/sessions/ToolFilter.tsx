import { ListFilter } from "lucide-react";
import type { ReactNode } from "react";
import { Divided } from "../common/Divided";
import { plain } from "../common/format";
import { useT } from "../common/i18n";
import { MenuButton } from "../common/Menu";
import { flipTool, TERMINAL, type watchedTools } from "./view";

interface Props extends ReturnType<typeof watchedTools> {
  /** チェックを外したもの */
  off: string[];
  onChange: (off: string[]) => void;
}

/** 一覧に出すツールを、チェックを付け外しして選ぶボタン。 */
export function ToolFilter({ harnesses, apps, off, onChange }: Props) {
  const t = useT();
  const groups = [
    {
      title: t("tool.harness"),
      tools: harnesses.map(({ harness, name }) => ({ id: harness, name })),
    },
    {
      title: t("tool.app"),
      tools: [
        ...apps.map(({ origin, name }) => ({ id: origin, name })),
        { id: TERMINAL, name: t("tool.terminal") },
      ],
    },
  ].map(({ title, tools }) => ({
    title,
    tools: tools.map((tool) => ({ ...tool, on: !off.includes(tool.id) })),
  }));
  const ids = groups.map(({ tools }) => tools.map(({ id }) => id));
  const all = groups.flatMap(({ tools }) => tools);
  const chosen = all.filter(({ on }) => on);

  // 1つだけに絞った欄は、その名前で示す。
  const narrowed = groups.filter(({ tools }) => tools.some(({ on }) => !on));
  const names = narrowed.map(({ tools }) => tools.filter(({ on }) => on).map(({ name }) => name));
  const value = !narrowed.length
    ? t("tool.all")
    : names.every((group) => group.length === 1)
      ? names.flat()
      : `${t("tool.label")} ${chosen.length}/${all.length}`;

  return (
    <MenuButton
      className="tool"
      label={t("tool.label")}
      value={plain(value)}
      face={
        <>
          <ListFilter size={16} strokeWidth={1.7} aria-hidden />
          <span>
            <Divided items={value} oneLine />
          </span>
        </>
      }
    >
      {/* 続けて付け外しできるよう、押しても閉じない。 */}
      <div className="tool-choices" onClick={(event) => event.stopPropagation()}>
        <Choice
          checked={!narrowed.length}
          mixed={narrowed.length > 0 && chosen.length > 0}
          onChange={() => onChange(narrowed.length ? [] : ids.flat())}
        >
          {t("tool.all")}
        </Choice>
        {groups.map(({ title, tools }) => (
          <div key={title} role="group" aria-label={title}>
            <div className="tool-group">{title}</div>
            {tools.map(({ id, name, on }) => (
              <Choice key={id} checked={on} onChange={() => onChange(flipTool(ids, off, id))}>
                {name}
              </Choice>
            ))}
          </div>
        ))}
      </div>
    </MenuButton>
  );
}

interface ChoiceProps {
  checked: boolean;
  /** 一部だけを選んでいる */
  mixed?: boolean;
  onChange: () => void;
  children: ReactNode;
}

function Choice({ checked, mixed = false, onChange, children }: ChoiceProps) {
  return (
    <label className="menu-choice">
      <input
        type="checkbox"
        checked={checked}
        ref={(box) => {
          if (box) box.indeterminate = mixed;
        }}
        onChange={onChange}
      />
      {children}
    </label>
  );
}
