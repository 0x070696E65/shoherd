import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Settings as SettingsIcon } from "lucide-react";
import { useCallback, useMemo, useRef, useState, type ReactNode } from "react";
import { api, type Info, type LogSource, type Settings } from "./api";
import { Brand } from "./common/Brand";
import { describeError } from "./common/errors";
import { shortenHome } from "./common/format";
import { translator, TranslatorContext, useT } from "./common/i18n";
import { useStored } from "./common/stored";
import { ToastProvider, useToast } from "./common/toast";
import { DiskPanel } from "./disk/DiskPanel";
import { useDocumentLanguage } from "./effects/useDocumentLanguage";
import { useNotices } from "./effects/useNotices";
import { SessionsPanel } from "./sessions/SessionsPanel";
import { useOpenSession } from "./sessions/useOpenSession";
import { PROVIDERS } from "./settings/providers";
import { SettingsPanel, type Section } from "./settings/SettingsPanel";
import { UpdateButton } from "./update/UpdateButton";
import { useCheckUpdate } from "./update/useUpdate";

const TABS = ["sessions", "history", "memory", "storage"] as const;
const SCREENS = [...TABS, "settings"] as const;
type Screen = (typeof SCREENS)[number];

/** 開いている画面と、それを選んだときのアプリの起動の時刻 */
type Opened = [launchedAt: number, screen: Screen];

const INTERVAL = 2000;
/** 変えると、ツールを調べ直す設定 */
const PLACES: (keyof Settings)[] = [
  "claudeHome",
  "codexHome",
  "claudeOthers",
  "codexOthers",
  "claudeCommand",
  "codexCommand",
  "agyCommand",
  "grokCommand",
  "opencodeCommand",
];

export default function App() {
  const start = useQuery({
    queryKey: ["start"],
    queryFn: async () => {
      const [info, settings] = await Promise.all([api.info(), api.settings()]);
      return { info, settings };
    },
  });
  if (start.data) return <Started {...start.data} />;
  return (
    <Localized language={navigator.language}>
      <Starting error={start.error} onRetry={() => void start.refetch()} />
    </Localized>
  );
}

function Localized({ language, children }: { language: string; children: ReactNode }) {
  const t = useMemo(() => translator(language), [language]);
  useDocumentLanguage(t.language);
  return (
    <TranslatorContext value={t}>
      <ToastProvider>{children}</ToastProvider>
    </TranslatorContext>
  );
}

function Starting({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const t = useT();
  return (
    <main className="starting">
      {error === null ? (
        t("common.loading")
      ) : (
        <>
          <p role="alert">{t("monitor.failed", { reason: describeError(error, t) })}</p>
          <button type="button" className="btn" onClick={onRetry}>
            {t("common.retry")}
          </button>
        </>
      )}
    </main>
  );
}

/** 起動したときの値から始め、設定を変えたら手元の値を先に変える。 */
function Started(start: { info: Info; settings: Settings }) {
  const [info, setInfo] = useState(start.info);
  const [settings, setSettings] = useState(start.settings);
  const { language } = settings;
  return (
    <Localized language={language === "auto" ? info.systemLanguage : language}>
      <Main {...{ info, setInfo, settings, setSettings }} />
    </Localized>
  );
}

interface MainProps {
  info: Info;
  setInfo: (info: Info) => void;
  settings: Settings;
  setSettings: (settings: Settings) => void;
}

function Main({ info, setInfo, settings, setSettings }: MainProps) {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  const [screen, setScreen] = useScreen(info.launchedAt);
  const [section, setSection] = useState<Section>("monitoring");
  const { check } = useCheckUpdate();
  const { snapshot, failure, refresh } = useSnapshot(screen === "sessions");
  const { open: openSource, onOpened, guide } = useOpenSession(refresh, info.home);
  const openSettings = () => {
    if (screen !== "settings") setSection("monitoring");
    setScreen("settings");
  };
  useNotices((notice) => {
    switch (notice.type) {
      case "open-settings":
        return openSettings();
      case "check-update":
        setScreen("settings");
        setSection("update");
        return check();
      case "session-opened":
        return void onOpened(notice.detail);
      case "updated":
        return toast(t("update.done", { version: notice.detail }));
      case "update-failed":
        return toast(t("update.failed", { reason: describeError(notice.detail, t) }));
    }
  });
  const latest = useRef(settings);
  const saving = useRef(Promise.resolve());

  // 続けて変えても、前の変更を古い値で上書きしないよう、順に保存する。
  const change = (patch: Partial<Settings>) => {
    const next = { ...latest.current, ...patch };
    latest.current = next;
    setSettings(next);
    const save = async () => {
      try {
        const saved = await api.updateSettings(next);
        if (latest.current === next) {
          latest.current = saved;
          setSettings(saved);
        }
        if (PLACES.some((place) => place in patch)) {
          void client.invalidateQueries({ queryKey: PROVIDERS });
          setInfo(await api.info());
        }
        // セッションの画面で変えたときに、次に取りに行くのを待たせない。
        if ("listedHours" in patch) await refresh();
      } catch (error) {
        toast(t("settings.failed", { reason: describeError(error, t) }));
        const saved = await api.settings();
        latest.current = saved;
        setSettings(saved);
      }
    };
    saving.current = saving.current.then(save).catch(() => {});
  };

  return (
    <>
      <nav className="app-nav" aria-label={t("nav.main")} data-tauri-drag-region="deep">
        <Brand />
        <div className="tabs">
          {TABS.map((name) => (
            <button
              key={name}
              type="button"
              className="tab"
              aria-current={screen === name ? "page" : undefined}
              onClick={() => setScreen(name)}
            >
              {t(`nav.${name}`)}
            </button>
          ))}
        </div>
        <UpdateButton />
        <button
          type="button"
          className="tab settings"
          aria-label={t("nav.settings")}
          title={t("nav.settings")}
          aria-current={screen === "settings" ? "page" : undefined}
          onClick={openSettings}
        >
          <SettingsIcon size={18} strokeWidth={1.7} aria-hidden />
        </button>
      </nav>
      <main>
        {screen === "sessions" && !settings.welcomed && (
          <Welcome
            info={info}
            onSettings={openSettings}
            onClose={() => change({ welcomed: true })}
          />
        )}
        {screen === "sessions" && failure !== null && (
          <p className="failure" role="alert">
            {t("monitor.failed", { reason: describeError(failure, t) })}
          </p>
        )}
        {screen === "sessions" && snapshot && (
          <SessionsPanel {...{ snapshot, settings, info, refresh, change, openSource }} />
        )}
        {(screen === "storage" || screen === "memory" || screen === "history") && (
          <DiskPanel key={screen} view={screen} info={info} />
        )}
        {screen === "settings" && (
          <SettingsPanel {...{ settings, info, change, section, setSection }} />
        )}
        {guide}
      </main>
    </>
  );
}

/** ウィンドウを作り直しても同じ画面に戻り、アプリを起動し直したらセッションから始める。 */
function useScreen(launchedAt: number) {
  const isCurrent = (value: unknown): value is Opened =>
    Array.isArray(value) && value[0] === launchedAt && SCREENS.includes(value[1]);
  const [[, screen], setOpened] = useStored<Opened>("screen", [launchedAt, "sessions"], isCurrent);
  return [screen, (next: Screen) => setOpened([launchedAt, next])] as const;
}

/** 画面が見えている間だけ、監視の結果を取りに行く。 */
function useSnapshot(shown: boolean) {
  const { data, error, refetch } = useQuery({
    queryKey: ["snapshot"],
    queryFn: api.snapshot,
    enabled: shown,
    staleTime: 0,
    refetchInterval: INTERVAL,
  });
  // 操作の直後に呼ぶと、先に頼んでいた古い結果は捨てて取り直す。
  const refresh = useCallback(async () => (await refetch()).data, [refetch]);
  return { snapshot: data, failure: error, refresh };
}

interface WelcomeProps {
  info: Info;
  onSettings: () => void;
  onClose: () => void;
}

function Welcome({ info, onSettings, onClose }: WelcomeProps) {
  const t = useT();
  const describe = (source: LogSource) => {
    const tool = source.label;
    if (source.state === "found") return t("welcome.found", { tool, count: source.log_files ?? 0 });
    const path = shortenHome(source.path, info.home);
    return t(source.state === "missing" ? "welcome.missing" : "welcome.unreadable", { tool, path });
  };
  const hasProblem = info.sources.some((source) => source.state !== "found");
  return (
    <aside className="welcome" aria-label={t("welcome.title")}>
      <strong>{t("welcome.title")}</strong>
      <ul>
        {info.sources.map((source) => (
          <li key={source.harness}>{describe(source)}</li>
        ))}
      </ul>
      <p>{t("welcome.note")}</p>
      {hasProblem && <p>{t("welcome.help")}</p>}
      <div className="dialog-actions">
        {hasProblem && (
          <button type="button" className="btn" onClick={onSettings}>
            {t("welcome.settings")}
          </button>
        )}
        <button type="button" className="btn" onClick={onClose}>
          {t("common.close")}
        </button>
      </div>
    </aside>
  );
}
