import { Check } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type IconPreview, type Info, type Settings } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { MenuButton } from "../common/Menu";
import { useToast } from "../common/toast";
import { Creator } from "./Creator";
import { Card, Row, Toggle } from "./fields";

interface Props {
  settings: Settings;
  info: Info;
  /** この項目を開いているか */
  isShown: boolean;
  change: (patch: Partial<Settings>) => void;
}

export function IconCard({ settings, info, isShown, change }: Props) {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  const { data: preview } = useQuery({
    queryKey: ["custom-icon"],
    queryFn: api.customIcon,
    gcTime: 0,
  });
  const fail = (error: unknown) => toast(t("icon.failed", { reason: describeError(error, t) }));
  const { trayAnimation, useCustomIcon, customIcon } = settings;
  const standard = { isCustom: false, name: t("icon.standard"), picture: <Wave /> };
  const custom = customIcon !== null && {
    isCustom: true,
    name: customIcon,
    picture: preview && <Picture preview={preview} />,
  };
  const icons = custom ? [standard, custom] : [standard];
  const chosen = (useCustomIcon && custom) || standard;

  return (
    <Card title={t("icon.card")}>
      {/* Linux では、アイコンを動かせない。 */}
      {info.platform === "macos" && (
        <Toggle
          label={t("settings.trayAnimation")}
          note={t("settings.trayAnimationNote")}
          checked={trayAnimation}
          onChange={(checked) => change({ trayAnimation: checked })}
        />
      )}
      <Row label={t("icon.choice")}>
        {(id) => (
          <MenuButton
            id={id}
            className="field icon-choice"
            label={t("icon.choice")}
            value={chosen.name}
            face={
              <>
                {chosen.picture}
                <span>{chosen.name}</span>
              </>
            }
          >
            {icons.map((icon) => (
              <button
                key={String(icon.isCustom)}
                type="button"
                className="choice icon-choice"
                aria-pressed={icon === chosen}
                onClick={() => change({ useCustomIcon: icon.isCustom })}
              >
                {icon.picture}
                <span>{icon.name}</span>
                {icon === chosen && <Check size={14} aria-hidden />}
              </button>
            ))}
          </MenuButton>
        )}
      </Row>
      <Creator
        kind="icon"
        icons={info.toolIcons}
        isShown={isShown}
        saved={settings.iconMaker}
        onSelect={(iconMaker) => change({ iconMaker })}
        create={api.createIcon}
        canRefine
        adopt={() =>
          api.adoptIcon().then(() => client.invalidateQueries({ queryKey: ["custom-icon"] }))
        }
        onAdopt={(name) => change({ customIcon: name, useCustomIcon: true })}
        fail={fail}
      >
        {(created, title) => (
          <span className="icon-large">
            <Picture preview={created.preview} label={title} />
          </span>
        )}
      </Creator>
    </Card>
  );
}

/** 標準の波。形は `icons/tray/normal.png` に合わせる。 */
function Wave() {
  return (
    <svg className="icon-picture" viewBox="0 0 44 44" aria-hidden>
      <path d="M3.9 21.5H13.6L18.7 5.5L25.6 37.5L29.6 21.5H40.1" />
    </svg>
  );
}

interface PictureProps {
  preview: IconPreview;
  label?: string;
}

/** 作ったアイコンの、動く見本。 */
function Picture({ preview, label = "" }: PictureProps) {
  return (
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcSet={preview.still} />
      <img className="icon-picture" src={preview.moving} alt={label} />
    </picture>
  );
}
