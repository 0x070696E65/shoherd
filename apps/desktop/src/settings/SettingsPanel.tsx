import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Bell,
  CircleArrowUp,
  Eye,
  Image,
  Info as InfoIcon,
  Languages,
  Plug,
  Power,
  Volume2,
} from "lucide-react";
import { useRef, type ReactNode } from "react";
import { api, type Info, type Settings } from "../api";
import { describeError } from "../common/errors";
import { LANGUAGES, useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { UpdateCard } from "../update/UpdateCard";
import { AboutCard } from "./AboutCard";
import { Card, Row, Toggle } from "./fields";
import { IconCard } from "./IconCard";
import { McpCards } from "./McpCards";
import { MonitoringCards } from "./MonitoringCards";
import { SoundCard } from "./SoundCard";

const SECTIONS = [
  ["monitoring", Eye],
  ["mcp", Plug],
  ["notifications", Bell],
  ["language", Languages],
  ["startup", Power],
  ["sound", Volume2],
  ["icon", Image],
  ["update", CircleArrowUp],
  ["about", InfoIcon],
] as const;
export type Section = (typeof SECTIONS)[number][0];

interface Props {
  settings: Settings;
  info: Info;
  change: (patch: Partial<Settings>) => void;
  section: Section;
  setSection: (section: Section) => void;
}

export function SettingsPanel({ settings, info, change, section: current, setSection }: Props) {
  const t = useT();
  const body = useRef<HTMLDivElement>(null);
  const show = (section: Section) => {
    setSection(section);
    body.current?.scrollTo(0, 0);
  };
  const cards: Record<Section, ReactNode> = {
    monitoring: (
      <MonitoringCards {...{ settings, info, change }} isShown={current === "monitoring"} />
    ),
    mcp: <McpCards {...{ settings, info, change }} isShown={current === "mcp"} />,
    notifications: <NotificationCard {...{ settings, change }} />,
    language: <LanguageCard {...{ settings, change }} />,
    startup: <StartupCard {...{ settings, change }} platform={info.platform} />,
    icon: <IconCard {...{ settings, info, change }} isShown={current === "icon"} />,
    sound: <SoundCard {...{ settings, info, change }} isShown={current === "sound"} />,
    update: <UpdateCard {...{ settings, change }} />,
    about: <AboutCard />,
  };

  return (
    <section className="panel settings-panel" aria-label={t("nav.settings")}>
      <nav className="settings-menu" aria-label={t("settings.sections")}>
        {SECTIONS.map(([section, Icon]) => (
          <button
            key={section}
            type="button"
            className="tab"
            aria-current={current === section ? "true" : undefined}
            onClick={() => show(section)}
          >
            <Icon size={15} strokeWidth={1.7} aria-hidden />
            {t(`settings.section.${section}`)}
          </button>
        ))}
      </nav>
      <div className="settings-body" ref={body}>
        {/* AI に頼んでいる途中で項目を移っても消えないよう、隠すだけにする。 */}
        {SECTIONS.map(([section]) => (
          <div key={section} className="settings-section" hidden={current !== section}>
            {cards[section]}
          </div>
        ))}
      </div>
    </section>
  );
}

type CardProps = Pick<Props, "settings" | "change">;

function NotificationCard({ settings, change }: CardProps) {
  const t = useT();
  return (
    <Card title={t("settings.section.notifications")}>
      <Toggle
        label={t("settings.notifyWaiting")}
        note={t("settings.notifyWaitingNote")}
        checked={settings.notifyWaiting}
        onChange={(notifyWaiting) => change({ notifyWaiting })}
      />
      <Toggle
        label={t("settings.notifyWarnings")}
        note={t("settings.notifyWarningsNote")}
        checked={settings.notifyWarnings}
        onChange={(notifyWarnings) => change({ notifyWarnings })}
      />
      <Toggle
        label={t("settings.notifyCompletion")}
        note={t("settings.notifyCompletionNote")}
        checked={settings.notifyCompletion}
        onChange={(notifyCompletion) => change({ notifyCompletion })}
      />
    </Card>
  );
}

function LanguageCard({ settings, change }: CardProps) {
  const t = useT();
  return (
    <Card title={t("settings.section.language")}>
      <Row label={t("settings.language")} note={t("settings.languageNote")}>
        {(id) => (
          <select
            id={id}
            className="field"
            value={settings.language}
            onChange={(event) => change({ language: event.target.value })}
          >
            <option value="auto">{t("settings.languageAuto")}</option>
            {LANGUAGES.map(([code, name]) => (
              <option key={code} value={code}>
                {name}
              </option>
            ))}
          </select>
        )}
      </Row>
    </Card>
  );
}

function StartupCard({ settings, platform, change }: CardProps & { platform: string }) {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  // 開発中のビルドなど、登録の状態を調べられない環境では切り替えを出さない。
  const { data: autostart } = useQuery({
    queryKey: ["autostart"],
    queryFn: api.autostart,
    gcTime: 0,
  });
  const toggleAutostart = (enabled: boolean) =>
    api.setAutostart(enabled).then(
      () => client.setQueryData(["autostart"], enabled),
      (error: unknown) => toast(t("settings.failed", { reason: describeError(error, t) })),
    );

  return (
    <Card title={t("settings.section.startup")}>
      {platform === "macos" && (
        <Toggle
          label={t("settings.trayOnly")}
          note={t("settings.trayOnlyNote")}
          checked={!settings.showInDock}
          onChange={(trayOnly) => change({ showInDock: !trayOnly })}
        />
      )}
      {autostart !== undefined && (
        <Toggle
          label={t("settings.autostart")}
          note={t("settings.autostartNote")}
          checked={autostart}
          onChange={toggleAutostart}
        />
      )}
    </Card>
  );
}
