import type { MarkColor, OpenWith, Session } from "../api";
import { useT } from "../common/i18n";
import { Menu, MenuItem, type Anchor } from "../common/Menu";
import { ColorPicker } from "./ColorPicker";

interface SessionMenuProps {
  session: Session;
  anchor: Anchor;
  fileManager: string;
  readOnly: boolean;
  onClose: () => void;
  onOpen: () => void;
  onOpenWith: (openWith: OpenWith) => void;
  onCopy: (text: string) => void;
  onTerminate: () => void;
  onExclude: () => void;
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
      <MenuItem danger onSelect={props.onExclude}>
        {t("menu.exclude")}
      </MenuItem>
      {!props.readOnly && (
        <MenuItem danger onSelect={props.onTrash}>
          {t("menu.trash")}
        </MenuItem>
      )}
    </Menu>
  );
}

/** 作業フォルダに対する操作。 */
function WorkspaceItems({ session, fileManager, onOpenWith, onCopy }: SessionMenuProps) {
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
      <MenuItem onSelect={() => onCopy(cwd)}>{t("menu.copyPath")}</MenuItem>
      {pids.length > 0 && (
        <MenuItem onSelect={() => onCopy(`ps -o pid,etime,command -p ${pids.join(",")}`)}>
          {t("menu.copyPids")}
        </MenuItem>
      )}
    </>
  );
}
