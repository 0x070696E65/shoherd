import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type IconPreview, type Info, type Settings } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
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
  const isCustom = useCustomIcon && customIcon !== null;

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
          <>
            {isCustom && preview && <Icon preview={preview} label={customIcon} />}
            <select
              id={id}
              className="field"
              value={isCustom ? "custom" : "standard"}
              onChange={(event) => change({ useCustomIcon: event.target.value === "custom" })}
            >
              <option value="standard">{t("icon.standard")}</option>
              {customIcon !== null && <option value="custom">{customIcon}</option>}
            </select>
          </>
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
        {(created, title) => <Icon preview={created.preview} label={title} isLarge />}
      </Creator>
    </Card>
  );
}

interface IconProps {
  preview: IconPreview;
  label: string;
  isLarge?: boolean;
}

/** 明るいメニューバーと暗いメニューバーでの見え方。大きい見本も添えられる。 */
function Icon({ preview, label, isLarge = false }: IconProps) {
  const image = (alt: string) => (
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcSet={preview.still} />
      <img src={preview.moving} alt={alt} />
    </picture>
  );
  return (
    <span className="icon-preview">
      {isLarge && <span className="large">{image("")}</span>}
      <span className="light">{image(label)}</span>
      <span className="dark">{image("")}</span>
    </span>
  );
}
