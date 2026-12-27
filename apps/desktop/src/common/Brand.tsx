import { useState } from "react";
import foreground from "../../logos/shoherd-foreground.svg";
import icon from "../../logos/shoherd-icon.svg";
import name from "../../logos/shoherd-logo-white.svg";
import { api, type Logo } from "../api";
import { describeError } from "./errors";
import { useT } from "./i18n";
import { Menu, type Anchor } from "./Menu";
import { Sheep } from "./Sheep";
import { useToast } from "./toast";
import { useOpenLink } from "./useOpenLink";

const LOGOS: [Logo, string][] = [
  ["icon", icon],
  ["foreground", foreground],
  ["name", name],
];

/** 左上の印。押すと GitHub を開き、右クリックでロゴを保存できる。 */
export function Brand() {
  const t = useT();
  const toast = useToast();
  const open = useOpenLink();
  const [anchor, setAnchor] = useState<Anchor>();
  const save = async (logos: Logo[]) => {
    try {
      if (await api.saveLogos(logos)) toast(t("logo.saved"));
    } catch (error) {
      toast(t("network.exportFailed", { reason: describeError(error, t) }));
    }
  };
  return (
    <>
      <button
        type="button"
        className="brand"
        title={t("logo.github")}
        onClick={open("github")}
        onContextMenu={(event) => {
          event.preventDefault();
          const { left, bottom } = event.currentTarget.getBoundingClientRect();
          setAnchor({ x: left, y: bottom + 8 });
        }}
      >
        <Sheep />
        ShoHerd
      </button>
      {anchor && (
        <Menu label={t("logo.download")} anchor={anchor} onClose={() => setAnchor(undefined)}>
          <Logos save={(logos) => void save(logos)} />
        </Menu>
      )}
    </>
  );
}

function Logos({ save }: { save: (logos: Logo[]) => void }) {
  const t = useT();
  const [chosen, setChosen] = useState(LOGOS.map(([logo]) => logo));
  return (
    <>
      {/* 続けて付け外しできるよう、押しても閉じない。 */}
      <div onClick={(event) => event.stopPropagation()}>
        {LOGOS.map(([logo, image]) => (
          <label key={logo} className="menu-choice logo-choice">
            <input
              type="checkbox"
              checked={chosen.includes(logo)}
              onChange={() =>
                setChosen(
                  chosen.includes(logo) ? chosen.filter((one) => one !== logo) : [...chosen, logo],
                )
              }
            />
            <img src={image} alt="" />
            {t(`logo.${logo}`)}
          </label>
        ))}
      </div>
      <button
        type="button"
        className="btn logo-save"
        disabled={!chosen.length}
        onClick={() => save(chosen)}
      >
        {t("settings.download")}
      </button>
    </>
  );
}
