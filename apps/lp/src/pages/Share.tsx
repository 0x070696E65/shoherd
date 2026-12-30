import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { COPY } from "../copy";
import type { Locale } from "../locales";
import { Bubble, Check, Folder, Spinner } from "../parts/icons";
import { Sheep } from "../parts/Sheep";
import { titlesOf } from "../parts/titles";
import { ToolIcon, type ToolId } from "../parts/Tool";
import { clock } from "../shared/format";

const CPU = [14, 24, 26, 18, 20, 26, 24, 20, 20, 24, 26, 18, 22, 28, 28];
const GPU = [18, 16, 22, 25, 23, 17, 14, 19, 24, 26, 21, 18, 22, 27, 24];
const MEMORY = [24, 25, 24, 26, 24, 26, 25, 26, 26, 25, 27, 26, 27, 26, 28];

/** 細い棒を並べたグラフ。最後の1本が今の値 */
function Bars({ heights }: { heights: number[] }) {
  const bars = heights.map((height, index) => `M${index * 6 + 1.5} 28v-${height}`);
  return (
    <svg className="bars" width={heights.length * 6 - 3} height={28}>
      <path d={bars.slice(0, -1).join("")} />
      <path d={bars.at(-1)} />
    </svg>
  );
}

type Session = {
  state: "running" | "waiting" | "completed";
  icon: ReactNode;
  tool: ToolId;
  name: string;
  folder: string;
  doing: string;
  at: string;
  seconds: number;
  tokens: number;
};

/** SNS でリンクを貼ったときに出る画像の中身。トップページの冒頭と同じ並びで、窓の中は3つのセッションだけにする。 */
function Share({ locale }: { locale: Locale }) {
  const { app, h1 } = COPY[locale];
  const title = titlesOf(locale);
  const sessions: Session[] = [
    {
      state: "running",
      icon: <Spinner />,
      tool: "claude-code",
      name: title.sort,
      folder: "web-ui",
      doing: "Bash: pnpm test",
      at: "09:13:56",
      seconds: 360,
      tokens: 42_000,
    },
    {
      state: "waiting",
      icon: <Bubble />,
      tool: "codex",
      name: title.migration,
      folder: "api-server",
      doing: app["summary.question"].replace("{text}", title.question),
      at: "09:13:01",
      seconds: 659,
      tokens: 42_000,
    },
    {
      state: "completed",
      icon: <Check />,
      tool: "antigravity",
      name: title.filter,
      folder: "search-api",
      doing: title.filtered,
      at: "09:12:40",
      seconds: 180,
      tokens: 83_120,
    },
  ];
  return (
    <body>
      <h1>
        {h1.map((line) => (
          <span key={line}>{line}</span>
        ))}
      </h1>
      <aside>
        <Sheep />
        9:41
      </aside>
      <main>
        <header>
          <i />
          <i />
          <i />
          <Sheep />
          ShoHerd
        </header>
        <section>
          <h2>
            <b>{app["group.watching"]}</b>
            {sessions.length}
            <span>{app["usage.cpu"]}</span>
            <Bars heights={CPU} />
            <b>56%</b>
            <span>{app["usage.gpu"]}</span>
            <Bars heights={GPU} />
            <b>34%</b>
            <span>{app["usage.memory"]}</span>
            <Bars heights={MEMORY} />
            <b>2.7 GB</b>
          </h2>
          <ul>
            {sessions.map(({ state, icon, tool, name, folder, doing, at, seconds, tokens }) => (
              <li key={state} className={state}>
                <ToolIcon id={tool} />
                <div className="work">
                  <b>{name}</b>
                  <p>
                    <Folder />
                    <span>{folder}</span>
                    {doing}
                  </p>
                </div>
                <div className="state">
                  {icon}
                  <b>{app[`status.${state}`]}</b>
                  <small>{at}</small>
                </div>
                <div className="spent">
                  <time>{clock(seconds)}</time>
                  <small>
                    {app["row.tokens"].replace("{count}", tokens.toLocaleString(locale))}
                  </small>
                </div>
              </li>
            ))}
          </ul>
        </section>
      </main>
    </body>
  );
}

/** `origin` は、画像と CSS を読む開発用サーバー。 */
export const renderShare = (locale: Locale, origin: string) =>
  `<!doctype html>${renderToStaticMarkup(
    <html lang={locale}>
      <head>
        <meta charSet="utf-8" />
        <base href={origin} />
        <link rel="stylesheet" href="/style/share.css" />
      </head>
      <Share locale={locale} />
    </html>,
  )}`;
