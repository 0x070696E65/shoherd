import { COPY } from "../copy";
import type { Locale } from "../locales";
import { Connections } from "./Connections";
import { ContextPile } from "./ContextPile";
import { Phrases, Sentences } from "./Phrases";
import { Running } from "./Running";
import { Sheep } from "./Sheep";

/** 確認できることの一覧と、その見本。client/looks.ts が切り替える。狭い画面では、上から順に並べる。 */
export function Looks({ locale }: { locale: Locale }) {
  const { app, sections } = COPY[locale];
  const looks = [
    { ...sections.running, name: "running", scene: <Running locale={locale} app={app} /> },
    {
      ...sections.context,
      name: "context",
      scene: (
        <>
          <img src={`/assets/screens/context.${locale}.webp`} alt="" loading="lazy" />
          <div className="pile">
            <Sheep nod={20} />
            <ContextPile app={app} />
          </div>
        </>
      ),
    },
    {
      ...sections.network,
      name: "network",
      scene: <Connections locale={locale} app={app} />,
    },
  ];
  return (
    <ul className="wrap looks" id="features">
      {looks.map(({ title, body, name, scene }, index) => (
        <li key={name} className={index === 0 ? "on" : undefined}>
          <div className="look-words">
            <h2>
              <button type="button" aria-pressed={index === 0}>
                <Phrases>{title}</Phrases>
              </button>
            </h2>
            <p>
              <Sentences>{body}</Sentences>
            </p>
            <i className="stay" />
          </div>
          <div className={`look-scene see-${name}`}>{scene}</div>
        </li>
      ))}
    </ul>
  );
}
