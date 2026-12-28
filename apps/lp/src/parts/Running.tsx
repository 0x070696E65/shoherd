import lives from "../assets/app/live.json";
import type { AppText } from "../copy";
import type { Locale } from "../locales";
import { clock } from "../shared/format";
import { Spinner } from "./icons";
import { Notice } from "./Notice";
import { runningOf } from "./titles";
import { at, RUNNING, type Lives } from "./window";

const LIVES = lives as Lives;

/** 進行中のセッションだけが並ぶアプリの画面。一番上の1つが終わった画面に替わり、通知が出る。 */
export function Running({ locale, app }: { locale: Locale; app: AppText }) {
  const { spinners, times } = LIVES[locale].running;
  // 終わる会話が一番上に来る。
  const rows = runningOf(locale);
  const finished = rows[rows.length - 1];
  const shown = [finished, ...rows.slice(0, -1)];
  return (
    <>
      <div className="now">
        {["running", "finished"].map((name) => (
          <img
            key={name}
            className={name}
            src={`/assets/app/${name}.${locale}.webp`}
            {...RUNNING}
            alt=""
            loading="lazy"
          />
        ))}
        {spinners.map((box, index) => (
          <span key={box.join()} className={index === 0 ? "ends" : undefined} style={at(box)}>
            <Spinner />
          </span>
        ))}
        {times.map((box, index) => (
          <time
            key={box.join()}
            className={index === 0 ? "ends" : undefined}
            data-from={shown[index][2]}
            style={at(box)}
          >
            {clock(shown[index][2])}
          </time>
        ))}
      </div>
      <Notice title={`${app["status.completed"]} | web-ui`}>{finished[1]}</Notice>
    </>
  );
}
