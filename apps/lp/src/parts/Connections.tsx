import type { CSSProperties } from "react";
import lives from "../assets/app/live.json";
import type { AppText } from "../copy";
import type { Locale } from "../locales";
import { Sheep } from "./Sheep";
import { NETWORK, type Lives } from "./window";

const LIVES = lives as Lives;
/** 一覧の上から5行と同じ通信。古い順で、量は多いほうを出す */
const CALLS = [
  { host: "api.anthropic.com", kind: "network.kind.model", amount: "↑ 92 KB" },
  { host: "mcp.context7.com", kind: "network.kind.mcp", amount: "↓ 18 KB" },
  { host: "vite.dev", kind: "network.kind.web", amount: "↓ 43 KB" },
  { host: "github.com", kind: "network.kind.command", amount: "↑ 48 KB" },
  { host: "api.anthropic.com", kind: "network.kind.model", amount: "↑ 98 KB" },
] as const;

/** 羊が相手と通信するたびに、アプリのネットワークの一覧に1行増える。 */
export function Connections({ locale, app }: { locale: Locale; app: AppText }) {
  const screen = (
    <img src={`/assets/app/network.${locale}.webp`} {...NETWORK} alt="" loading="lazy" />
  );
  return (
    <>
      <Sheep />
      <ul className="calls">
        {CALLS.map(({ host, kind, amount }, index) => (
          <li key={amount} style={{ "--order": index } as CSSProperties}>
            <span className={amount.startsWith("↓") ? "wire incoming" : "wire"}>
              <i>{amount}</i>
            </span>
            <p>
              <b>{host}</b>
              {app[kind]}
            </p>
          </li>
        ))}
      </ul>
      <div className="log" style={{ "--rows": `${LIVES[locale].rows}px` } as CSSProperties}>
        <div>
          {screen}
          <div className="log-rows">{screen}</div>
        </div>
      </div>
    </>
  );
}
