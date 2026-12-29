import type { ReactNode } from "react";
import type { MarkColor, OpenWith, Session } from "../api";
import { useT } from "../common/i18n";
import { Menu, MenuItem, type Anchor } from "../common/Menu";
import { ColorPicker } from "./ColorPicker";
import { sourceName } from "./text";

interface WorkspaceMenuProps {
  session: Session;
  anchor: Anchor;
  fileManager: string;
  onClose: () => void;
  onOpen: () => void;
  onOpenWith: (openWith: OpenWith) => void;
  onCopy: (text: string) => void;
}

interface SessionMenuProps extends WorkspaceMenuProps {
  readOnly: boolean;
  onTerminate: () => void;
  onExclude: (exclude: boolean) => void;
  onTrash: () => void;
  onColor: (color: MarkColor | null) => void;
}

export function SessionMenu(props: SessionMenuProps) {
  const t = useT();
  const { session } = props;
  const canTerminate = !session.process.blocked && !props.readOnly;
  return (
    <Menu label={t("menu.label")} anchor={props.anchor} onClose={props.onClose}>
      <MenuItem onSelect={props.onOpen}>{t("menu.open")}</MenuItem>
      <WorkspaceItems {...props} />
      <hr />
      <ColorPicker value={session.color} onSelect={props.onColor} />
      <hr />
      {canTerminate && (
        <MenuItem danger onSelect={props.onTerminate}>
          {t("menu.terminate")}
        </MenuItem>
      )}
      {session.excluded ? (
        <MenuItem onSelect={() => props.onExclude(false)}>{t("exclude.resume")}</MenuItem>
      ) : (
        <MenuItem danger onSelect={() => props.onExclude(true)}>
          {t("menu.exclude")}
        </MenuItem>
      )}
      {/* OpenCode は、すべての会話を1つの DB に入れるので、1つだけを移せない。 */}
      {!props.readOnly && session.harness !== "opencode" && (
        <MenuItem danger onSelect={props.onTrash}>
          {t("menu.trash")}
        </MenuItem>
      )}
    </Menu>
  );
}

/** 行のフォルダのアイコンから開く、作業フォルダのメニュー。 */
export function WorkspaceMenu(props: WorkspaceMenuProps) {
  const t = useT();
  const { session } = props;
  const isApp = ["t3-code", "orca", "cmux", "herdr"].includes(session.origin);
  return (
    <Menu label={session.project} anchor={props.anchor} onClose={props.onClose}>
      <WorkspaceItems {...props}>
        {isApp && (
          <MenuItem onSelect={props.onOpen}>
            {t("menu.openIn", { app: sourceName(session) })}
          </MenuItem>
        )}
        <hr />
      </WorkspaceItems>
    </Menu>
  );
}

interface WorkspaceItemsProps extends WorkspaceMenuProps {
  /** 開く項目とコピーの項目の間に置くもの */
  children?: ReactNode;
}

/** 作業フォルダに対する操作。 */
function WorkspaceItems(props: WorkspaceItemsProps) {
  const { session, fileManager, onOpenWith, onCopy } = props;
  const t = useT();
  const { cwd, summary } = session;
  if (!cwd) return null;
  const pids = summary.kind === "orphan" ? summary.leftovers.map((left) => left.pid) : [];
  return (
    <>
      <MenuItem onSelect={() => onOpenWith("terminal")}>{t("menu.terminal")}</MenuItem>
      <MenuItem onSelect={() => onOpenWith("files")}>
        {t("menu.files", { app: fileManager })}
      </MenuItem>
      <MenuItem onSelect={() => onOpenWith("editor")}>{t("menu.editor")}</MenuItem>
      {props.children}
      <MenuItem onSelect={() => onCopy(cwd)}>{t("menu.copyPath")}</MenuItem>
      {pids.length > 0 && (
        <MenuItem onSelect={() => onCopy(`ps -o pid,etime,command -p ${pids.join(",")}`)}>
          {t("menu.copyPids")}
        </MenuItem>
      )}
    </>
  );
}
