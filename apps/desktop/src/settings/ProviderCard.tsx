import { ChevronDown, Plus, X } from "lucide-react";
import { Fragment, useId, useState } from "react";
import {
  api,
  type Harness,
  type Info,
  type KeyOf,
  type Provider,
  type Settings,
  type SwitchKey,
} from "../api";
import { Divided } from "../common/Divided";
import { describeError } from "../common/errors";
import { present, shortenHome } from "../common/format";
import { useT, type Key } from "../common/i18n";
import { useToast } from "../common/toast";
import { useEventListener } from "../effects/useEventListener";
import { DownloadButton } from "./DownloadButton";
import { Card, DraftInput } from "./fields";
import { LoginButton, LoginCode, LogoutButton, useIsLoggingIn } from "./LoginButton";
import { isMissing, PROVIDER_NAMES, useProviders } from "./providers";
import { ToolIcon } from "../common/ToolIcon";

interface Tool {
  harness: Harness;
  /** コマンドの名前 */
  program: string;
  watched: SwitchKey;
  command: KeyOf<string | null>;
  /** 保存先を変えられるツールだけが持つ */
  home?: KeyOf<string | null>;
  others?: KeyOf<string[]>;
}

const TOOLS: Tool[] = [
  {
    harness: "claude-code",
    program: "claude",
    watched: "claudeCode",
    command: "claudeCommand",
    home: "claudeHome",
    others: "claudeOthers",
  },
  {
    harness: "codex",
    program: "codex",
    watched: "codex",
    command: "codexCommand",
    home: "codexHome",
    others: "codexOthers",
  },
  { harness: "agy", program: "agy", watched: "agy", command: "agyCommand" },
  { harness: "grok", program: "grok", watched: "grok", command: "grokCommand" },
  {
    harness: "opencode",
    program: "opencode",
    watched: "opencode",
    command: "opencodeCommand",
  },
];

interface Props {
  settings: Settings;
  info: Info;
  /** この項目を開いているか */
  isShown: boolean;
  change: (patch: Partial<Settings>) => void;
}

/** 各ツールの状態、監視するか、保存先とコマンドの場所。 */
export function ProviderCard({ isShown, ...rest }: Props) {
  const t = useT();
  const { data, isError, refetch } = useProviders(isShown);
  // 入れて戻ってきたら、「ダウンロード」を「ログイン」に替える。
  useEventListener("focus", () => {
    if (isShown && data?.some(isMissing)) void refetch({ cancelRefetch: false });
  });
  return (
    <Card title={t("settings.section.providers")}>
      {TOOLS.map((tool) => (
        <Row
          key={tool.harness}
          tool={tool}
          accounts={isError ? [] : data?.filter((one) => one.harness === tool.harness)}
          {...rest}
        />
      ))}
    </Card>
  );
}

interface RowProps extends Omit<Props, "isShown"> {
  tool: Tool;
  /** 最初が、ふだん使うもの。調べている間は `undefined` */
  accounts: Provider[] | undefined;
}

function Row({ tool, accounts, settings, info, change }: RowProps) {
  const t = useT();
  const details = useId();
  const [isOpen, setIsOpen] = useState(false);
  const name = PROVIDER_NAMES[tool.harness];
  const main = accounts && (accounts[0] ?? null);
  return (
    <div className="provider">
      <div className="provider-head">
        <button
          type="button"
          className="provider-toggle"
          aria-expanded={isOpen}
          aria-controls={details}
          onClick={() => setIsOpen(!isOpen)}
        >
          <ToolIcon name={name} icon={info.toolIcons[tool.harness]} />
          <span>
            <span className="setting-label">{name}</span>
            <State account={main} showsVersion />
          </span>
        </button>
        {main && isMissing(main) && <DownloadButton link={tool.harness} name={name} />}
        {main && !info.readOnly && <LoginButton account={main} />}
        <input
          className="switch"
          type="checkbox"
          role="switch"
          aria-label={t("providers.watchTool", { tool: name })}
          checked={settings[tool.watched]}
          onChange={(event) => change({ [tool.watched]: event.target.checked })}
        />
        <ChevronDown className="provider-mark" size={16} aria-hidden />
      </div>
      {main && <LoginCode account={main} />}
      {isOpen && (
        <div className="provider-details" id={details}>
          <Details {...{ tool, accounts, settings, info, change }} />
        </div>
      )}
    </div>
  );
}

interface StateProps {
  /** `undefined` は調べている間、`null` は調べられなかったとき */
  account: Provider | null | undefined;
  showsVersion?: boolean;
}

/** ログインの状態と、CLI の版。 */
function State({ account, showsVersion = false }: StateProps) {
  const t = useT();
  const isLoggingIn = useIsLoggingIn(account);
  if (account === undefined) {
    return <span className="setting-note">{t("providers.checking")}</span>;
  }
  if (isLoggingIn) {
    return (
      <span className="setting-note provider-state out" role="status">
        {t(account?.harness === "opencode" ? "providers.loggingInTerminal" : "providers.loggingIn")}
      </span>
    );
  }
  const [state, text] = describe(account);
  const version = showsVersion && account?.version;
  return (
    <span className={`setting-note provider-state ${state}`}>
      <Divided items={present([t(text), version && `v${version}`])} oneLine />
    </span>
  );
}

function describe(account: Provider | null): [string, Key] {
  if (!account) return ["off", "providers.unknown"];
  if (isMissing(account)) return ["off", "providers.notInstalled"];
  if (!account.installed) return ["off", "providers.missing"];
  if (account.home && !account.exists) return ["out", "providers.noFolder"];
  if (account.signedIn === null) return ["off", "providers.unknown"];
  return account.signedIn ? ["in", "providers.signedIn"] : ["out", "providers.signedOut"];
}

function Details({ tool, accounts, settings, info, change }: RowProps) {
  const t = useT();
  const { harness, program, home, others, command } = tool;
  const name = PROVIDER_NAMES[harness];
  const source = info.sources.find((one) => one.harness === harness)?.path ?? "";
  // ログのフォルダ（`projects` など）でなく、その上のフォルダを出す。
  const main = accounts?.[0];
  const usual = main?.path ?? source.replace(/\/(projects|sessions)$/, "");
  const found = main?.foundCommand;
  // 「ログアウト」を2つ並べない。別のアカウントの行に出ている間は、そちらだけにする。
  // OpenCode は、いくつもの会社にログインできるので、どれからかをターミナルで選ぶ。
  const canLogOut =
    harness !== "opencode" && main?.signedIn && !accounts?.slice(1).some((one) => one.signedIn);
  return (
    <>
      {home ? (
        <PathField
          label={t("providers.home")}
          name={t("providers.homeOf", { tool: name })}
          placeholder={shortenHome(usual, info.home)}
          value={settings[home]}
          pick={() => api.pickLogFolder(harness)}
          onChange={(path) => change({ [home]: path })}
        />
      ) : (
        <div className="provider-field">
          <span>{t("providers.home")}</span>
          <span className="mono">{shortenHome(usual, info.home)}</span>
        </div>
      )}
      {others && (
        <Accounts
          {...{ harness, accounts, info }}
          paths={settings[others]}
          onChange={(paths) => change({ [others]: paths })}
        />
      )}
      <PathField
        label={t("providers.command")}
        name={t("providers.commandOf", { tool: name })}
        placeholder={found ? shortenHome(found, info.home) : program}
        value={settings[command]}
        pick={() => api.pickCommand(harness)}
        onChange={(path) => change({ [command]: path })}
      />
      {canLogOut && !info.readOnly && (
        <div className="provider-field provider-logout">
          <LogoutButton account={main} />
        </div>
      )}
    </>
  );
}

interface AccountsProps extends Pick<RowProps, "accounts" | "info"> {
  harness: Harness;
  paths: string[];
  onChange: (paths: string[]) => void;
}

/** 別のアカウントの保存先。 */
function Accounts({ harness, accounts, info, paths, onChange }: AccountsProps) {
  const t = useT();
  const toast = useToast();
  const [isPicking, pick] = usePick(() => api.pickLogFolder(harness));
  const add = async () => {
    const path = await pick();
    if (path === null) return;
    if (paths.includes(path) || accounts?.some((one) => one.path === path)) {
      toast(t("providers.duplicate"));
    } else onChange([...paths, path]);
  };
  return (
    <>
      {paths.map((path) => {
        const shown = shortenHome(path, info.home);
        const account = accounts && (accounts.find((one) => one.home === path) ?? null);
        return (
          <Fragment key={path}>
            <div className="provider-field">
              <span>{t("providers.other")}</span>
              <span className="provider-account">
                <span className="mono">{shown}</span>
                <State account={account} />
              </span>
              <span className="provider-actions">
                {account && !info.readOnly && <LoginButton account={account} />}
                {account && !info.readOnly && <LogoutButton account={account} />}
                <button
                  type="button"
                  className="btn icon-button"
                  aria-label={t("providers.remove", { path: shown })}
                  title={t("providers.remove", { path: shown })}
                  onClick={() => onChange(paths.filter((one) => one !== path))}
                >
                  <X size={14} aria-hidden />
                </button>
              </span>
            </div>
            {account && <LoginCode account={account} />}
          </Fragment>
        );
      })}
      <div className="provider-field">
        <button type="button" className="btn provider-add" disabled={isPicking} onClick={add}>
          <Plus size={13} aria-hidden />
          {t("providers.add")}
        </button>
      </div>
    </>
  );
}

/** OS の画面で場所を選ばせる。取り消したときと、出せなかったときは `null` */
function usePick(ask: () => Promise<string | null>): [boolean, () => Promise<string | null>] {
  const t = useT();
  const toast = useToast();
  const [isPicking, setIsPicking] = useState(false);
  const pick = async () => {
    setIsPicking(true);
    try {
      return await ask();
    } catch (error) {
      toast(t("settings.pickFailed", { reason: describeError(error, t) }));
      return null;
    } finally {
      setIsPicking(false);
    }
  };
  return [isPicking, pick];
}

interface PathFieldProps {
  label: string;
  /** ほかのツールの欄と見分けられる名前 */
  name: string;
  placeholder: string;
  value: string | null;
  pick: () => Promise<string | null>;
  onChange: (value: string | null) => void;
}

function PathField({ label, name, placeholder, value, pick, onChange }: PathFieldProps) {
  const t = useT();
  const toast = useToast();
  const [isPicking, ask] = usePick(pick);
  const commit = (text: string) => {
    const next = text.trim() || null;
    if (next && !/^(\/|~\/|~$)/.test(next)) {
      toast(t("settings.badPath"));
      return;
    }
    if (next !== value) onChange(next);
  };
  return (
    <div className="provider-field">
      <span aria-hidden>{label}</span>
      <DraftInput
        className="field mono"
        aria-label={name}
        placeholder={placeholder}
        spellCheck={false}
        value={value ?? ""}
        commit={commit}
      />
      <button
        type="button"
        className="btn"
        aria-label={`${name}: ${t("settings.browse")}`}
        disabled={isPicking}
        onClick={async () => {
          const picked = await ask();
          if (picked !== null) commit(picked);
        }}
      >
        {t("settings.browse")}
      </button>
    </div>
  );
}
