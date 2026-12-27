import { useQuery } from "@tanstack/react-query";
import { api, type Info, type Settings } from "../api";
import { useT } from "../common/i18n";
import { useEventListener } from "../effects/useEventListener";
import { appsOn } from "../sessions/view";
import { DownloadButton } from "./DownloadButton";
import { Card, Toggle } from "./fields";
import { ToolIcon } from "../common/ToolIcon";

interface Props {
  settings: Settings;
  info: Info;
  /** この項目を開いているか */
  isShown: boolean;
  change: (patch: Partial<Settings>) => void;
}

/** 監視するアプリ。 */
export function AppCard({ settings, info, isShown, change }: Props) {
  const t = useT();
  const apps = appsOn(info.platform);
  const { data: installed, refetch } = useQuery({
    queryKey: ["installed-apps"],
    queryFn: api.installedApps,
    enabled: isShown,
    staleTime: 0,
  });
  // 入れて戻ってきたら、ボタンを消す。
  useEventListener("focus", () => {
    if (isShown && installed && apps.some(({ origin }) => !(origin in installed))) void refetch();
  });
  return (
    <Card title={t("tool.app")}>
      {apps.map(({ setting, origin, name }) => (
        <Toggle
          key={setting}
          label={name}
          icon={<ToolIcon name={name} icon={installed?.[origin] ?? info.appIcons[origin]} />}
          checked={settings[setting]}
          onChange={(checked) => change({ [setting]: checked })}
        >
          {installed && !(origin in installed) && <DownloadButton link={origin} name={name} />}
        </Toggle>
      ))}
    </Card>
  );
}
