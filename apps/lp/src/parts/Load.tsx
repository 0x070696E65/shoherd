import type { Copy, AppText } from "../copy";
import type { Locale } from "../locales";
import { STAGES } from "../shared/stages";
import { Check, MenuBarEnd, Spinner } from "./icons";
import { Sheep } from "./Sheep";
import { titlesOf } from "./titles";
import { ToolIcon, type ToolId } from "./Tool";

type Props = { locale: Locale; app: AppText; stages: Copy["stages"] };

/** セッションの忙しさに合わせて走る羊。client/load.ts が段階を切り替える。 */
export function Load({ locale, app, stages }: Props) {
  const title = titlesOf(locale);
  const jobs: [ToolId, string][] = [
    ["claude-code", title.login],
    ["codex", title.filter],
    ["t3-code", title.nightly],
  ];
  return (
    <div className="load">
      <div className="menu-bar">
        <Sheep pace={STAGES[0].pace} isGrounded />
        <span className="unnoticed">
          <i />
          {jobs.length}
        </span>
        <MenuBarEnd />
      </div>
      <ul className="jobs">
        <li className="labels">
          <span>{app["usage.cpu"]}</span>
          <span>{app["usage.gpu"]}</span>
          <span>{app["usage.memory"]}</span>
        </li>
        {jobs.map(([tool, name]) => (
          <li key={name} className="job">
            <ToolIcon id={tool} />
            <b>{name}</b>
            <span className="status">
              <span>
                <Spinner />
                {app["status.running"]}
              </span>
              <span>
                <Check />
                {app["status.completed"]}
              </span>
            </span>
            <span className="cpu" />
            <span className="gpu" />
            <span className="memory" />
          </li>
        ))}
      </ul>
      <div className="stages">
        {stages.map(({ name, note }) => (
          <button key={name} type="button" aria-pressed="false">
            <b>{name}</b>
            <span>{note}</span>
            <i />
          </button>
        ))}
      </div>
    </div>
  );
}
