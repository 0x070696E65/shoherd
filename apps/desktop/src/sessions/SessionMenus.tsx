import type { OpenWith, Session } from "../api";
import { useT } from "../common/i18n";
import { Menu, MenuItem, type Anchor } from "../common/Menu";
import { sourceName } from "./text";

interface SessionMenuProps {
  session: Session;
  anchor: Anchor;
  readOnly: boolean;
  onClose: () => void;
  onOpen: () => void;
  onTerminate: () => void;
  onExclude: () => void;
}

export function SessionMenu(props: SessionMenuProps) {
  const t = useT();
  const { blocked } = props.session.process;
  const reason = blocked ? t(`block.${blocked}`) : props.readOnly ? t("app.readOnlyNote") : undefined;
  return (
    <Menu label={t("menu.label")} anchor={props.anchor} onClose={props.onClose}>
      <MenuItem onSelect={props.onOpen}>{t("menu.open")}</MenuItem>
      <hr />
      <MenuItem danger blocked={reason} onSelect={props.onTerminate}>
        {t("menu.terminate")}
      </MenuItem>
      <MenuItem danger onSelect={props.onExclude}>
        {t("menu.exclude")}
      </MenuItem>
    </Menu>
  );
}

interface WorkspaceMenuProps {
  session: Session;
  anchor: Anchor;
  fileManager: string;
  onClose: () => void;
  onOpenWith: (openWith: OpenWith) => void;
  onOpenSource: () => void;
  onCopy: (text: string) => void;
}

export function WorkspaceMenu(props: WorkspaceMenuProps) {
  const t = useT();
  const { session } = props;
  const isApp = ["t3-code", "orca"].includes(session.origin);
  const pids =
    session.summary.kind === "orphan" ? session.summary.leftovers.map((left) => left.pid) : [];
  return (
    <Menu label={session.project} anchor={props.anchor} onClose={props.onClose}>
      <MenuItem onSelect={() => props.onOpenWith("terminal")}>{t("menu.terminal")}</MenuItem>
      <MenuItem onSelect={() => props.onOpenWith("files")}>
        {t("menu.files", { app: props.fileManager })}
      </MenuItem>
      <MenuItem onSelect={() => props.onOpenWith("editor")}>{t("menu.editor")}</MenuItem>
      {isApp && (
        <MenuItem onSelect={props.onOpenSource}>
          {t("menu.openIn", { app: sourceName(session) })}
        </MenuItem>
      )}
      <hr />
      <MenuItem onSelect={() => props.onCopy(session.cwd ?? "")}>{t("menu.copyPath")}</MenuItem>
      {pids.length > 0 && (
        <MenuItem onSelect={() => props.onCopy(`ps -o pid,etime,command -p ${pids.join(",")}`)}>
          {t("menu.copyPids")}
        </MenuItem>
      )}
    </Menu>
  );
}
