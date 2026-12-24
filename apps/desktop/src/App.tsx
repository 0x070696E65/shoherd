import { Activity, Settings as SettingsIcon } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, type Info, type LogSource, type Settings, type Snapshot } from "./api";
import { describeError } from "./common/errors";
import { shortenHome } from "./common/format";
import { translator, TranslatorContext, useT } from "./common/i18n";
import { oneOf, useStored } from "./common/stored";
import { ToastProvider, useToast } from "./common/toast";
import { DiskPanel } from "./disk/DiskPanel";
import { SessionsPanel } from "./sessions/SessionsPanel";
import { useOpenSession } from "./sessions/useOpenSession";
import { SettingsPanel } from "./settings/SettingsPanel";

const TABS = ["sessions", "storage", "memory", "history"] as const;
const SCREENS = [...TABS, "settings"] as const;
type Screen = (typeof SCREENS)[number];

const INTERVAL = 2000;

export default function App() {
  const [info, setInfo] = useState<Info>();
  const [settings, setSettings] = useState<Settings>();
  const [error, setError] = useState<unknown>();

  const load = useCallback(() => {
    setError(undefined);
    Promise.all([api.info(), api.settings()]).then(([nextInfo, nextSettings]) => {
      setInfo(nextInfo);
      setSettings(nextSettings);
    }, setError);
  }, []);
  useEffect(load, [load]);

  const system = info?.systemLanguage ?? navigator.language;
  const chosen = settings?.language ?? "auto";
  const language = chosen === "auto" ? system : chosen;
  const t = useMemo(() => translator(language), [language]);
  useEffect(() => {
    document.documentElement.lang = t.language;
  }, [t]);

  return (
    <TranslatorContext value={t}>
      <ToastProvider>
        {info && settings ? (
          <Main {...{ info, setInfo, settings, setSettings }} />
        ) : (
          <main className="starting">
            {error === undefined ? (
              t("common.loading")
            ) : (
              <>
                <p role="alert">{t("monitor.failed", { reason: describeError(error, t) })}</p>
                <button type="button" className="btn" onClick={load}>
                  {t("common.retry")}
                </button>
              </>
            )}
          </main>
        )}
      </ToastProvider>
    </TranslatorContext>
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
  const [screen, setScreen] = useStored<Screen>("screen", "sessions", oneOf(SCREENS));
  const { snapshot, failure, refresh } = useSnapshot(screen === "sessions");
  const { seen, open: openSource, guide } = useOpenSession(snapshot, refresh, info.home);
  useEffect(() => {
    scrollTo(0, 0);
  }, [screen]);
  // メニューの「設定」が選ばれると、Rust 側が知らせる。
  useEffect(() => {
    const openSettings = () => setScreen("settings");
    addEventListener("open-settings", openSettings);
    return () => removeEventListener("open-settings", openSettings);
  }, [setScreen]);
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
        if (latest.current !== next) return;
        latest.current = saved;
        setSettings(saved);
        if ("claudeHome" in patch || "codexHome" in patch) setInfo(await api.info());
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
      <nav
        className={info.platform === "macos" ? "app-nav overlay" : "app-nav"}
        aria-label={t("nav.main")}
        data-tauri-drag-region="deep"
      >
        <div className="brand">
          <Activity size={20} strokeWidth={1.8} aria-hidden />
          Capataz
        </div>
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
        <button
          type="button"
          className="tab settings"
          aria-label={t("nav.settings")}
          title={t("nav.settings")}
          aria-current={screen === "settings" ? "page" : undefined}
          onClick={() => setScreen("settings")}
        >
          <SettingsIcon size={18} strokeWidth={1.7} aria-hidden />
        </button>
      </nav>
      <main>
        {screen === "sessions" && !settings.welcomed && (
          <Welcome
            info={info}
            onSettings={() => setScreen("settings")}
            onClose={() => change({ welcomed: true })}
          />
        )}
        {screen === "sessions" && failure !== undefined && (
          <p className="failure" role="alert">
            {t("monitor.failed", { reason: describeError(failure, t) })}
          </p>
        )}
        {screen === "sessions" && snapshot && (
          <SessionsPanel {...{ snapshot, settings, info, refresh, seen, openSource }} />
        )}
        {(screen === "storage" || screen === "memory" || screen === "history") && (
          <DiskPanel key={screen} view={screen} info={info} />
        )}
        {screen === "settings" && <SettingsPanel {...{ settings, info, change }} />}
        {guide}
      </main>
    </>
  );
}

/** 画面が見えている間だけ、監視の結果を取りに行く。 */
function useSnapshot(shown: boolean) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [failure, setFailure] = useState<unknown>();

  // 操作の直後に取った新しい結果を、遅れて届いた古い結果で戻さない。
  // 時計は戻ることがあるので、頼んだ順で比べる。
  const asked = useRef(0);
  const shownOrder = useRef(0);

  const refresh = useCallback(async () => {
    const order = ++asked.current;
    try {
      const next = await api.snapshot();
      if (order < shownOrder.current) return next;
      shownOrder.current = order;
      setSnapshot(next);
      setFailure(undefined);
      return next;
    } catch (error) {
      setFailure(error);
      return undefined;
    }
  }, []);

  useEffect(() => {
    if (!shown) return;
    let timer: ReturnType<typeof setTimeout>;
    let current = true;
    const loop = async () => {
      if (!document.hidden) await refresh();
      if (current) timer = setTimeout(loop, INTERVAL);
    };
    const onVisible = () => {
      if (!document.hidden) refresh();
    };
    loop();
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      current = false;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [shown, refresh]);

  return { snapshot, failure, refresh };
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
