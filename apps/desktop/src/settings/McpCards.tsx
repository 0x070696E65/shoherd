import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Copy, SquareTerminal } from "lucide-react";
import { useState } from "react";
import { api, type Harness, type Info, type McpTool, type Settings } from "../api";
import { describeError } from "../common/errors";
import { shortenHome } from "../common/format";
import { useT } from "../common/i18n";
import { MenuButton, MenuItem } from "../common/Menu";
import { useToast } from "../common/toast";
import { ToolIcon } from "../common/ToolIcon";
import { useEventListener } from "../effects/useEventListener";
import { Card, Row, Toggle } from "./fields";
import { FoldRow } from "./FoldRow";
import { PROVIDER_NAMES } from "./providers";

const MCP_TOOLS = "mcp-tools";
const TOOLS = Object.keys(PROVIDER_NAMES) as Harness[];
/** 登録してあるアカウントごとの、見た目と文 */
const STATES = {
  all: ["in", "mcp.registered"],
  some: ["out", "mcp.partly"],
  none: ["", "mcp.unregistered"],
} as const;

interface Props {
  settings: Settings;
  info: Info;
  /** この項目を開いているか */
  isShown: boolean;
  change: (patch: Partial<Settings>) => void;
}

/** エージェントに ShoHerd を使わせる登録と、渡す内容。 */
export function McpCards({ settings, info, isShown, change }: Props) {
  const t = useT();
  const [isProject, setIsProject] = useState(false);
  const [chosen, setChosen] = useState<string>();
  const { data: projects } = useQuery({
    queryKey: ["mcp-projects"],
    queryFn: api.mcpProjects,
    enabled: isShown && isProject,
    staleTime: 0,
  });
  // 一覧の順は変わっていくので、初めに選んだものを覚える。
  if (chosen === undefined && projects?.[0]) setChosen(projects[0]);

  const project = isProject ? chosen : null;
  const isReady = project !== undefined;
  const {
    data: tools,
    isPlaceholderData: isOld,
    refetch,
  } = useQuery({
    queryKey: [MCP_TOOLS, project],
    queryFn: () => api.mcpTools(project ?? null),
    enabled: isShown && isReady,
    // 登録先を替えても、読み終わるまで行を閉じない。
    placeholderData: keepPreviousData,
    staleTime: 0,
  });
  const { data: apps } = useQuery({
    queryKey: ["installed-apps"],
    queryFn: api.installedApps,
    enabled: isShown,
    staleTime: 0,
  });
  // ターミナルなどで変えて戻ってきたら、今の状態に合わせる。
  useEventListener("focus", () => {
    if (isShown && isReady) void refetch();
  });
  // コマンドが見えることに気づけるよう、使える最初の行は開いておく。
  const first = tools?.find((tool) => tool.installed)?.harness;
  const scopes = (
    <div className="segments" role="group" aria-label={t("mcp.scope")}>
      {[false, true].map((one) => (
        <button
          key={String(one)}
          type="button"
          aria-pressed={one === isProject}
          onClick={() => setIsProject(one)}
        >
          {t(one ? "mcp.project" : "mcp.everywhere")}
        </button>
      ))}
    </div>
  );
  return (
    <>
      <Card title={t("mcp.agents")} aside={scopes}>
        {isProject && (
          <ProjectRow home={info.home} projects={projects ?? []} {...{ chosen, setChosen }} />
        )}
        {isReady &&
          TOOLS.map((harness) => (
            <ToolRow
              key={harness}
              harness={harness}
              icon={info.toolIcons[harness]}
              tool={tools?.find((one) => one.harness === harness)}
              project={project}
              isFirst={harness === first}
              canChange={!info.readOnly && !isOld}
            />
          ))}
        {/* T3 Code は、登録したエージェントを自分の中で動かす。 */}
        {apps && "t3-code" in apps && (
          <Row
            label="T3 Code"
            icon={<ToolIcon name="T3 Code" icon={apps["t3-code"] ?? undefined} />}
            note={t("mcp.t3")}
          >
            {() => null}
          </Row>
        )}
      </Card>
      <Card title={t("mcp.contents")}>
        <Toggle
          label={t("mcp.share")}
          note={t("mcp.shareNote")}
          checked={settings.shareContents}
          onChange={(shareContents) => change({ shareContents })}
        />
      </Card>
    </>
  );
}

interface ProjectRowProps {
  home: string | null;
  projects: string[];
  chosen: string | undefined;
  setChosen: (project: string) => void;
}

/** 登録先のプロジェクト。最近使ったものから選ぶか、フォルダを指定する。 */
function ProjectRow({ home, projects, chosen, setChosen }: ProjectRowProps) {
  const t = useT();
  const toast = useToast();
  const pick = () =>
    api.pickMcpProject().then(
      (picked) => {
        if (picked !== null) setChosen(picked);
      },
      (error: unknown) => toast(describeError(error, t)),
    );
  if (chosen === undefined) {
    return (
      <Row label={t("mcp.project")}>
        {() => (
          <button type="button" className="btn" onClick={pick}>
            {t("mcp.pickProject")}
          </button>
        )}
      </Row>
    );
  }
  const name = shortenHome(chosen, home);
  return (
    <Row label={t("mcp.project")}>
      {(id) => (
        <MenuButton
          id={id}
          className="field project-choice"
          label={t("mcp.project")}
          value={name}
          face={<FolderPath path={name} />}
        >
          {[...new Set([chosen, ...projects])].map((one) => (
            <button
              key={one}
              type="button"
              className="choice"
              aria-pressed={one === chosen}
              onClick={() => setChosen(one)}
            >
              <FolderPath path={shortenHome(one, home)} />
              {one === chosen && <Check size={14} aria-hidden />}
            </button>
          ))}
          <MenuItem onSelect={() => void pick()}>{t("mcp.pickProject")}</MenuItem>
        </MenuButton>
      )}
    </Row>
  );
}

/** フォルダの場所。長ければ、名前を残して途中を省く。 */
function FolderPath({ path }: { path: string }) {
  const start = Math.max(path.lastIndexOf("/"), 0);
  return (
    <span className="folder-path" title={path}>
      <span>{path.slice(0, start)}</span>
      <span>{path.slice(start)}</span>
    </span>
  );
}

interface ToolRowProps {
  harness: Harness;
  icon: string | undefined;
  /** 調べている間は `undefined` */
  tool: McpTool | undefined;
  /** 登録先のプロジェクト。`null` なら、すべてのプロジェクト */
  project: string | null;
  isFirst: boolean;
  canChange: boolean;
}

function ToolRow({ harness, icon, tool, project, isFirst, canChange }: ToolRowProps) {
  const [isOpen, setIsOpen] = useState<boolean>();
  const name = PROVIDER_NAMES[harness];
  const isShown = isOpen ?? isFirst;
  const command = tool?.installed ? tool.command : null;
  return (
    <FoldRow
      name={name}
      icon={icon}
      state={<State tool={tool} />}
      isOpen={isShown}
      onToggle={() => setIsOpen(!isShown)}
      actions={
        tool?.installed &&
        canChange && <Actions key={project} name={name} tool={tool} project={project} />
      }
    >
      {command && (
        <Command
          name={name}
          text={command}
          run={canChange ? () => api.runMcpCommand(harness, project) : undefined}
        />
      )}
    </FoldRow>
  );
}

interface CommandProps {
  name: string;
  /** 1行に1つずつ並べたコマンド */
  text: string;
  run: (() => Promise<unknown>) | undefined;
}

/** ボタンを押したときに動くコマンド。写すか、ターミナルで動かせる。 */
function Command({ name, text, run }: CommandProps) {
  const t = useT();
  const toast = useToast();
  const fail = (error: unknown) => toast(describeError(error, t));
  return (
    <>
      <div className="command">
        <code>
          {text.split("\n").map((line) => (
            <span key={line}>{line}</span>
          ))}
        </code>
        <button
          type="button"
          className="btn icon-button"
          aria-label={t("mcp.copyOf", { name })}
          onClick={() =>
            navigator.clipboard.writeText(text).then(() => toast(t("menu.copied")), fail)
          }
        >
          <Copy size={14} aria-hidden />
        </button>
      </div>
      {run && (
        <button
          type="button"
          className="btn command-run"
          aria-label={t("mcp.runOf", { name })}
          onClick={() => run().catch(fail)}
        >
          <SquareTerminal size={14} aria-hidden />
          {t("mcp.run")}
        </button>
      )}
    </>
  );
}

function State({ tool }: { tool: McpTool | undefined }) {
  const t = useT();
  if (!tool) return t("providers.checking");
  if (!tool.installed) {
    return <span className="provider-state">{t("providers.notInstalled")}</span>;
  }
  const [look, text] = STATES[tool.registered];
  return <span className={`provider-state ${look}`}>{t(text)}</span>;
}

interface ActionsProps {
  name: string;
  tool: McpTool;
  project: string | null;
}

function Actions({ name, tool, project }: ActionsProps) {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  const { harness, registered } = tool;
  const { mutate, isPending } = useMutation({
    mutationFn: (wanted: boolean) => api.registerMcp(harness, project, wanted),
    networkMode: "always",
    onSuccess: (isDone, wanted) => {
      if (!isDone) toast(t(wanted ? "mcp.registerFailed" : "mcp.unregisterFailed", { name }));
      else if (wanted) toast(t("mcp.done", { name }));
    },
    onError: (error) => toast(describeError(error, t)),
    onSettled: () => client.invalidateQueries({ queryKey: [MCP_TOOLS] }),
  });

  // OpenCode には外すコマンドがないので、設定のファイルを開いて消してもらう。
  if (registered !== "none" && harness === "opencode") {
    return (
      <button
        type="button"
        className="btn"
        aria-label={t("mcp.openConfigOf", { name })}
        onClick={() =>
          api
            .openMcpConfig(harness, project)
            .catch((error: unknown) => toast(describeError(error, t)))
        }
      >
        {t("mcp.openConfig")}
      </button>
    );
  }
  // 一部のアカウントにだけ残っているときは、どちらにも進める。
  return (
    <>
      {registered !== "none" && (
        <button
          type="button"
          className="btn"
          aria-label={t("mcp.unregisterOf", { name })}
          disabled={isPending}
          onClick={() => mutate(false)}
        >
          {t("mcp.unregister")}
        </button>
      )}
      {registered !== "all" && (
        <button
          type="button"
          className="btn"
          aria-label={t("mcp.registerOf", { name })}
          disabled={isPending}
          onClick={() => mutate(true)}
        >
          {t("mcp.register")}
        </button>
      )}
    </>
  );
}
