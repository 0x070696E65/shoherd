import type { ReactNode } from "react";
import { Check } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type IconPreview, type Info, type Settings, type TrayIcon } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { MenuButton } from "../common/Menu";
import { useToast } from "../common/toast";
import { Creator } from "./Creator";
import { Card, Row, Toggle } from "./fields";

interface Choice {
  kind: TrayIcon;
  name: string;
  picture: ReactNode;
}

interface Props {
  settings: Settings;
  info: Info;
  /** この項目を開いているか */
  isShown: boolean;
  change: (patch: Partial<Settings>) => void;
}

const PREVIEWS = ["icon-previews"];

export function IconCard({ settings, info, isShown, change }: Props) {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  const { data: previews } = useQuery({
    queryKey: PREVIEWS,
    queryFn: api.iconPreviews,
    gcTime: 0,
  });
  const fail = (error: unknown) => toast(t("icon.failed", { reason: describeError(error, t) }));
  const { trayAnimation, trayIcon, customIcon } = settings;
  // Linux では、アイコンを動かせない。
  const canMove = info.platform === "macos";
  const isMoving = canMove && trayAnimation;
  const picture = (preview: IconPreview | null | undefined) =>
    preview && <Picture preview={preview} isMoving={isMoving} />;
  const builtIn = (kind: "sheep" | "dog" | "penguin" | "rocket"): Choice => ({
    kind,
    name: t(`icon.${kind}`),
    picture: picture(previews?.[kind]),
  });
  const sheep = builtIn("sheep");
  const icons: Choice[] = [
    sheep,
    builtIn("dog"),
    builtIn("penguin"),
    builtIn("rocket"),
    { kind: "wave", name: t("icon.wave"), picture: <Wave isMoving={isMoving} /> },
  ];
  if (customIcon !== null) {
    icons.push({ kind: "custom", name: customIcon, picture: picture(previews?.custom) });
  }
  const chosen = icons.find((icon) => icon.kind === trayIcon) ?? sheep;

  return (
    <Card title={t("icon.card")}>
      {canMove && (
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
                key={icon.kind}
                type="button"
                className="choice icon-choice"
                aria-pressed={icon === chosen}
                onClick={() => change({ trayIcon: icon.kind })}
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
        adopt={async () => {
          await api.adoptIcon();
          // 最初の見本を待っている途中だと、取り直しの頼みが無視される。
          await client.cancelQueries({ queryKey: PREVIEWS });
          await client.invalidateQueries({ queryKey: PREVIEWS });
        }}
        onAdopt={(name) => change({ customIcon: name, trayIcon: "custom" })}
        fail={fail}
      >
        {(created, title) => (
          <span className="icon-large">
            <Picture preview={created.preview} isMoving={isMoving} label={title} />
          </span>
        )}
      </Creator>
    </Card>
  );
}

/**
 * 波。形は `icons/tray/normal.png` に合わせる。
 * 左右の線は、流れても途切れない長さにし、はみ出す分は CSS で隠す。
 */
function Wave({ isMoving }: { isMoving: boolean }) {
  return (
    <svg className={`icon-picture ${isMoving ? "moving" : ""}`} viewBox="0 0 44 44" aria-hidden>
      <path d="M-20 21.5H13.6L18.7 5.5L25.6 37.5L29.6 21.5H64" />
    </svg>
  );
}

interface PictureProps {
  preview: IconPreview;
  isMoving: boolean;
  label?: string;
}

/** はじめからある絵や、作ったアイコンの見本。 */
function Picture({ preview, isMoving, label = "" }: PictureProps) {
  return (
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcSet={preview.still} />
      <img className="icon-picture" src={isMoving ? preview.moving : preview.still} alt={label} />
    </picture>
  );
}
