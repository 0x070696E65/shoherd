import type { Locale } from "../locales";
import { clock } from "../shared/format";
import { Spinner } from "./icons";
import { titlesOf } from "./titles";
import { ToolIcon, type ToolId } from "./Tool";

/** 進行中のセッションだけを抜き出した一覧。経過時間は client/clock.ts が進める。 */
export function Running({ locale, label }: { locale: Locale; label: string }) {
  const title = titlesOf(locale);
  // 名前と時間は、後ろに置くアプリの画面と同じにする。
  const rows: [ToolId, string, number][] = [
    ["t3-code", title.sort, 360],
    ["claude-code", title.types, 180],
    ["t3-code", title.tests, 181],
    ["t3-code", title.login, 420],
  ];
  return (
    <div className="running">
      <h3>
        {label} <span>{rows.length}</span>
      </h3>
      <ul>
        {rows.map(([tool, name, seconds]) => (
          <li key={name}>
            <Spinner />
            <ToolIcon id={tool} />
            <b>{name}</b>
            <time data-seconds={seconds}>{clock(seconds)}</time>
          </li>
        ))}
      </ul>
    </div>
  );
}
