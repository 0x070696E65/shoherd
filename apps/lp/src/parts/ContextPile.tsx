import type { AppText } from "../copy";

const PARTS = [
  ["context.part.tools", "0.4k"],
  ["context.part.system", "0.3k"],
  ["context.part.summary", "0.5k"],
  ["context.part.messages", "41k"],
] as const;

/** エージェントに与えているものと、そのトークン数。 */
export const ContextPile = ({ app }: { app: AppText }) => (
  <div className="pile-parts">
    {PARTS.map(([key, tokens]) => (
      <div key={key}>
        <b>{app[key]}</b>
        <span>{tokens}</span>
      </div>
    ))}
  </div>
);
