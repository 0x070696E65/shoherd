import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api, type Harness, type Info, type McpTool, type Settings } from "../api";
import { describeError } from "../common/errors";
import { useT } from "../common/i18n";
import { useToast } from "../common/toast";
import { ToolIcon } from "../common/ToolIcon";
import { useEventListener } from "../effects/useEventListener";
import { Card, Row, Toggle } from "./fields";
import { PROVIDER_NAMES } from "./providers";

const MCP_TOOLS = ["mcp-tools"];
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
  const { data: tools, refetch } = useQuery({
    queryKey: MCP_TOOLS,
    queryFn: api.mcpTools,
    enabled: isShown,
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
    if (isShown) void refetch();
  });
  return (
    <>
      <Card title={t("mcp.agents")}>
        {TOOLS.map((harness) => (
          <ToolRow
            key={harness}
            harness={harness}
            icon={info.toolIcons[harness]}
            tool={tools?.find((one) => one.harness === harness)}
            readOnly={info.readOnly}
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

interface ToolRowProps {
  harness: Harness;
  icon: string | undefined;
  /** 調べている間は `undefined` */
  tool: McpTool | undefined;
  readOnly: boolean;
}

function ToolRow({ harness, icon, tool, readOnly }: ToolRowProps) {
  const name = PROVIDER_NAMES[harness];
  return (
    <Row label={name} icon={<ToolIcon name={name} icon={icon} />} note={<State tool={tool} />}>
      {/* 名前を押しただけで登録しないように、ボタンと結び付けない。 */}
      {() => tool?.installed && !readOnly && <Actions name={name} tool={tool} />}
    </Row>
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

function Actions({ name, tool }: { name: string; tool: McpTool }) {
  const t = useT();
  const toast = useToast();
  const client = useQueryClient();
  const { harness, registered } = tool;
  const { mutate, isPending } = useMutation({
    mutationFn: (wanted: boolean) => api.registerMcp(harness, wanted),
    networkMode: "always",
    onSuccess: (isDone, wanted) => {
      if (!isDone) toast(t(wanted ? "mcp.registerFailed" : "mcp.unregisterFailed", { name }));
      else if (wanted) toast(t("mcp.done", { name }));
    },
    onError: (error) => toast(describeError(error, t)),
    onSettled: () => client.invalidateQueries({ queryKey: MCP_TOOLS }),
  });

  // OpenCode には外すコマンドがないので、設定のファイルを開いて消してもらう。
  if (registered !== "none" && harness === "opencode") {
    return (
      <button
        type="button"
        className="btn"
        aria-label={t("mcp.openConfigOf", { name })}
        onClick={() =>
          api.openMcpConfig(harness).catch((error: unknown) => toast(describeError(error, t)))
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
