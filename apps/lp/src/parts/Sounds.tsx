import type { AppText } from "../copy";
import type { Locale } from "../locales";
import { Play } from "./icons";
import { Sheep } from "./Sheep";
import { titlesOf } from "./titles";

type Props = { locale: Locale; app: AppText; prompts: string[] };

/** 完了の通知と、言葉から作った音の見本。client/sounds.ts が鳴らす。 */
export const Sounds = ({ locale, app, prompts }: Props) => (
  <div className="demo sounds">
    <i className="ripple" />
    <i className="ripple" />
    <i className="ripple" />
    <div className="notice">
      <i>
        <Sheep />
      </i>
      <p>
        <b>{app["status.completed"]} | photo-app</b>
        {titlesOf(locale).login}
      </p>
    </div>
    <canvas aria-hidden />
    <div className="prompts">
      {prompts.map((prompt, index) => (
        <button key={prompt} type="button" aria-pressed={index === 0}>
          <Play />
          {prompt}
        </button>
      ))}
    </div>
  </div>
);
