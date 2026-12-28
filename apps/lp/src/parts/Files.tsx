import type { AppText } from "../copy";
import type { Locale } from "../locales";
import { size } from "../shared/format";
import { Bin } from "./icons";
import { titlesOf } from "./titles";
import { ToolIcon, toolName, type ToolId } from "./Tool";

/** 大きい順に並べる。大きさは MB */
const FOLDERS: [ToolId, string, number, "notes" | "filter"][] = [
  ["claude-code", "~/photo-app/node_modules", 3070, "notes"],
  ["codex", "~/photo-app/dist", 2300, "filter"],
  ["claude-code", "~/map-app/node_modules", 1540, "notes"],
  ["claude-code", "~/photo-app/results", 1540, "notes"],
  ["codex", "~/map-app/dist", 768, "filter"],
];

type Props = { locale: Locale; app: AppText; heading: string };

/** エージェントが作ったフォルダの一覧。client/files.ts が、消す動きと合計を付ける。 */
export function Files({ locale, app, heading }: Props) {
  const title = titlesOf(locale);
  const largest = FOLDERS[0][2];
  return (
    <div className="files">
      <header>
        <b>{heading}</b>
        <span className="total" />
      </header>
      <ul>
        {FOLDERS.map(([tool, path, megabytes, job]) => (
          <li key={path} data-megabytes={megabytes}>
            <div>
              <ToolIcon id={tool} />
              <p>
                <b>{path}</b>
                <span>
                  {toolName(tool)}
                  <i />
                  {title[job]}
                </span>
              </p>
              <span className="bar">
                <i style={{ width: `${(megabytes / largest) * 100}%` }} />
              </span>
              <strong>{size(megabytes)}</strong>
              <button type="button" aria-label={`${app["cleanup.confirm"]}: ${path}`}>
                <Bin />
              </button>
            </div>
          </li>
        ))}
      </ul>
      <p className="moved" role="status">
        {app["cleanup.done"].replace(/\s*[(（].*/, "")}
      </p>
    </div>
  );
}
