import type { AppText } from "../copy";
import { Spinner } from "./icons";

const PARTS = [
  ["context.part.tools", "0.4k"],
  ["context.part.system", "0.3k"],
  ["context.part.summary", "0.5k"],
  ["context.part.messages", "41k"],
] as const;

/** エージェントに与えているものと、そのトークン数。client/looks.ts が、会話を増やしては圧縮する。 */
export const ContextPile = ({ app }: { app: AppText }) => (
  <div className="pile-parts">
    {PARTS.map(([key, tokens]) => (
      <div key={key}>
        <b>{app[key]}</b>
        {key === "context.part.messages" && (
          <em>
            <Spinner />
            {app["status.compacting"]}
          </em>
        )}
        <span>{tokens}</span>
      </div>
    ))}
  </div>
);
