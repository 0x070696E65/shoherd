import type { AppText } from "../copy";
import type { Locale } from "../locales";
import { Play } from "./icons";
import { Notice } from "./Notice";
import { titlesOf } from "./titles";

type Props = { locale: Locale; app: AppText; prompts: string[] };

/** 完了の通知と、言葉から作った音の見本。client/sounds.ts が鳴らす。 */
export const Sounds = ({ locale, app, prompts }: Props) => (
  <div className="demo sounds">
    <Notice title={`${app["status.completed"]} | web-ui`}>{titlesOf(locale).login}</Notice>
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
