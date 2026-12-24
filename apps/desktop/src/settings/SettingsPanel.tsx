import { useEffect, useId, useState, type ReactNode } from "react";
import { api, type Harness, type Info, type Settings } from "../api";
import { describeError } from "../common/errors";
import { shortenHome } from "../common/format";
import { LANGUAGES, useT } from "../common/i18n";
import { useToast } from "../common/toast";

interface Props {
  settings: Settings;
  info: Info;
  change: (patch: Partial<Settings>) => void;
}

export function SettingsPanel({ settings, info, change }: Props) {
  const t = useT();
  const toast = useToast();
  const [autostart, setAutostart] = useState<boolean>();
  const fail = (error: unknown) =>
    toast(t("settings.failed", { reason: describeError(error, t) }));

  useEffect(() => {
    // 開発中のビルドなど、登録の状態を調べられない環境では切り替えを出さない。
    api.autostart().then(setAutostart, () => setAutostart(undefined));
  }, []);

  const toggleAutostart = (enabled: boolean) =>
    api.setAutostart(enabled).then(() => setAutostart(enabled), fail);

  const pathOf = (harness: Harness) =>
    shortenHome(info.sources.find((one) => one.harness === harness)?.path ?? "", info.home);

  return (
    <section className="panel settings-panel" aria-label={t("nav.settings")}>
      <Card title={t("settings.monitoring")}>
        <Toggle
          label={t("settings.enable")}
          note={t("settings.enableNote")}
          checked={settings.monitoring}
          onChange={(monitoring) => change({ monitoring })}
        />
        <h3 className="setting-group">{t("settings.harness")}</h3>
        <Toggle
          label={t("settings.claude")}
          note={<span className="mono">{pathOf("claude-code")}</span>}
          checked={settings.claudeCode}
          onChange={(claudeCode) => change({ claudeCode })}
        />
        <PathInput
          label={t("settings.logFolder", { tool: "Claude Code" })}
          placeholder="/path/to/.claude"
          value={settings.claudeHome}
          onChange={(claudeHome) => change({ claudeHome })}
        />
        <Toggle
          label={t("settings.codex")}
          note={<span className="mono">{pathOf("codex")}</span>}
          checked={settings.codex}
          onChange={(codex) => change({ codex })}
        />
        <PathInput
          label={t("settings.logFolder", { tool: "Codex" })}
          placeholder="/path/to/.codex"
          value={settings.codexHome}
          onChange={(codexHome) => change({ codexHome })}
        />
        <h3 className="setting-group">{t("settings.orchestrator")}</h3>
        <Toggle
          label="T3 Code"
          note={<span className="mono">~/.t3/</span>}
          checked={settings.t3Code}
          onChange={(t3Code) => change({ t3Code })}
        />
      </Card>

      <Card title={t("settings.thresholds")}>
        <NumberInput
          label={t("settings.stalled")}
          note={t("settings.stalledNote")}
          unit={t("settings.minutes")}
          range={[1, 120]}
          value={settings.stalledMinutes}
          onChange={(stalledMinutes) => change({ stalledMinutes })}
        />
        <NumberInput
          label={t("settings.orphan")}
          note={t("settings.orphanNote")}
          unit={t("settings.seconds")}
          range={[5, 300]}
          value={settings.orphanSeconds}
          onChange={(orphanSeconds) => change({ orphanSeconds })}
        />
        <NumberInput
          label={t("settings.repeat")}
          note={t("settings.repeatNote")}
          unit={t("settings.minutes")}
          range={[1, 120]}
          value={settings.repeatMinutes}
          onChange={(repeatMinutes) => change({ repeatMinutes })}
        />
        <NumberInput
          label={t("settings.cpu")}
          note={t("settings.cpuNote")}
          unit="%"
          range={[1, 10_000]}
          value={settings.cpuWarning}
          onChange={(cpuWarning) => change({ cpuWarning })}
        />
        <NumberInput
          label={t("settings.memory")}
          note={t("settings.memoryNote")}
          unit="MB"
          range={[1, 1_048_576]}
          value={settings.memoryWarningMb}
          onChange={(memoryWarningMb) => change({ memoryWarningMb })}
        />
      </Card>

      <Card title={t("settings.app")}>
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
        <Toggle
          label={t("settings.sound")}
          note={t("settings.soundNote")}
          checked={settings.completionSound}
          onChange={(completionSound) => change({ completionSound })}
        >
          <button type="button" className="btn" onClick={() => api.previewSound().catch(fail)}>
            {t("settings.preview")}
          </button>
        </Toggle>
        {info.platform === "macos" && (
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
      <small>{t("settings.version", { version: info.version })}</small>
    </section>
  );
}

function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="card">
      <h2>{title}</h2>
      {children}
    </div>
  );
}

interface RowProps {
  label: string;
  note?: ReactNode;
  children: (id: string) => ReactNode;
}

function Row({ label, note, children }: RowProps) {
  const id = useId();
  return (
    <div className="setting-row">
      <div>
        <label className="setting-label" htmlFor={id}>
          {label}
        </label>
        {note && <div className="setting-note">{note}</div>}
      </div>
      <div className="setting-control">{children(id)}</div>
    </div>
  );
}

interface ToggleProps {
  label: string;
  note?: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  children?: ReactNode;
}

function Toggle({ label, note, checked, onChange, children }: ToggleProps) {
  return (
    <Row label={label} note={note}>
      {(id) => (
        <>
          {children}
          <input
            id={id}
            className="switch"
            type="checkbox"
            role="switch"
            checked={checked}
            onChange={(event) => onChange(event.target.checked)}
          />
        </>
      )}
    </Row>
  );
}

interface NumberInputProps {
  label: string;
  note: string;
  unit: string;
  range: [number, number];
  value: number;
  onChange: (value: number) => void;
}

/** 打っている途中の値は保存せず、確定したときに範囲へ収めて保存する。 */
function NumberInput({ label, note, unit, range: [min, max], value, onChange }: NumberInputProps) {
  const commit = (text: string) => {
    const typed = Math.round(Number(text));
    if (!text.trim() || !Number.isFinite(typed)) return String(value);
    const next = Math.min(max, Math.max(min, typed));
    if (next !== value) onChange(next);
    return String(next);
  };
  return (
    <Row label={label} note={note}>
      {(id) => (
        <>
          <DraftInput
            id={id}
            className="field number"
            type="number"
            min={min}
            max={max}
            value={String(value)}
            commit={commit}
          />
          {unit}
        </>
      )}
    </Row>
  );
}

interface PathInputProps {
  label: string;
  placeholder: string;
  value: string | null;
  onChange: (value: string | null) => void;
}

function PathInput({ label, placeholder, value, onChange }: PathInputProps) {
  const t = useT();
  const toast = useToast();
  const commit = (text: string) => {
    const next = text.trim() || null;
    if (next && !/^(\/|~\/|~$)/.test(next)) {
      toast(t("settings.badPath"));
      return value ?? "";
    }
    if (next !== value) onChange(next);
    return next ?? "";
  };
  return (
    <Row label={label} note={t("settings.logFolderNote")}>
      {(id) => (
        <DraftInput
          id={id}
          className="field path mono"
          placeholder={placeholder}
          spellCheck={false}
          value={value ?? ""}
          commit={commit}
        />
      )}
    </Row>
  );
}

interface DraftProps extends Omit<React.ComponentProps<"input">, "value"> {
  value: string;
  /** 確定した文字列を保存し、入力欄に残す文字列を返す */
  commit: (text: string) => string;
}

function DraftInput({ value, commit, ...rest }: DraftProps) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <input
      {...rest}
      value={draft}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={() => setDraft(commit(draft))}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing) event.currentTarget.blur();
      }}
    />
  );
}
