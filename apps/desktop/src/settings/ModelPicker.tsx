import { Check, ChevronDown } from "lucide-react";
import { useState } from "react";
import type { Info, Maker, Model, Provider } from "../api";
import { useT } from "../common/i18n";
import { Menu, type Anchor } from "../common/Menu";
import {
  accountName,
  canAsk,
  makerOf,
  PROVIDER_NAMES,
  select,
  suitable,
  type Selection,
} from "./providers";
import { ToolIcon } from "./ToolIcon";

interface Props {
  providers: Provider[];
  /** 今の選択 */
  value: Selection;
  icons: Info["toolIcons"];
  disabled: boolean;
  onSelect: (maker: Maker) => void;
}

/** 頼むツール、モデル、考える深さを選ぶボタン。 */
export function ModelPicker(props: Props) {
  const { value, icons, disabled } = props;
  const t = useT();
  const [anchor, setAnchor] = useState<Anchor>();
  const { provider, model, effort } = value;
  const name = model?.name ?? t("creator.standard");
  const depth = effort && t(`effort.${effort}`);
  return (
    <>
      <button
        type="button"
        className="btn model-button"
        aria-haspopup="dialog"
        aria-label={`${t("creator.model")}: ${[name, depth].filter(Boolean).join(" ")}`}
        disabled={disabled}
        onClick={(event) => {
          const { right, bottom, top } = event.currentTarget.getBoundingClientRect();
          setAnchor({ x: right, y: bottom + 6, top: top - 6, alignRight: true });
        }}
      >
        <ToolIcon name={PROVIDER_NAMES[provider.harness]} icon={icons[provider.harness]} />
        {name}
        {depth && <span className="sub">{depth}</span>}
        {provider.home && <span className="sub">{accountName(provider.home)}</span>}
        <ChevronDown size={13} aria-hidden />
      </button>
      {anchor && (
        <Menu label={t("creator.model")} anchor={anchor} onClose={() => setAnchor(undefined)}>
          <Choices {...props} />
        </Menu>
      )}
    </>
  );
}

function Choices({ providers, value, icons, onSelect }: Props) {
  const t = useT();
  const { provider, model, effort } = value;
  const [current, older] = [false, true].map((isOlder) =>
    provider.models.filter((one) => one.older === isOlder),
  );
  const show = (one: Model) => (
    <button
      key={one.id}
      type="button"
      className="model"
      aria-pressed={one.id === model?.id}
      // 開いたときに、選んでいるモデルが見える位置から始める。
      ref={(item) => {
        if (one.id === model?.id) item?.setAttribute("autofocus", "");
      }}
      onClick={() => onSelect(makerOf({ provider, model: one, effort: suitable(one, effort) }))}
    >
      {one.name}
      {one.id === model?.id && <Check size={14} aria-hidden />}
    </button>
  );
  return (
    // 続けてほかの項目も選べるよう、選んでも閉じない。
    <div className="model-choices" onClick={(event) => event.stopPropagation()}>
      <div className="segments" role="group" aria-label={t("creator.tool")}>
        {providers.filter(canAsk).map((one) => {
          const isChosen = one === provider;
          const saved = { ...makerOf(value), harness: one.harness, home: one.home };
          return (
            <button
              key={one.path}
              type="button"
              aria-pressed={isChosen}
              title={one.path}
              onClick={() => {
                const next = select([one], saved);
                if (next && !isChosen) onSelect(makerOf(next));
              }}
            >
              <ToolIcon name={PROVIDER_NAMES[one.harness]} icon={icons[one.harness]} />
              {one.home ? accountName(one.home) : PROVIDER_NAMES[one.harness]}
            </button>
          );
        })}
      </div>
      <div className="models">
        {provider.models.length === 0 && (
          <button type="button" className="model" aria-pressed>
            {t("creator.standard")}
            <Check size={14} aria-hidden />
          </button>
        )}
        {current.map(show)}
        {older.length > 0 && <div className="setting-note">{t("creator.older")}</div>}
        {older.map(show)}
      </div>
      <div className="efforts">
        <div className="setting-note">{t("creator.effort")}</div>
        <div className="segments" role="group" aria-label={t("creator.effort")}>
          {model?.efforts.map((one) => (
            <button
              key={one}
              type="button"
              aria-pressed={one === effort}
              onClick={() => onSelect(makerOf({ provider, model, effort: one }))}
            >
              {t(`effort.${one}`)}
            </button>
          ))}
          {!model?.efforts.length && (
            <button type="button" disabled>
              {t("creator.fixed")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
