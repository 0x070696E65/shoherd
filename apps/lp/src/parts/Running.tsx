import type { CSSProperties } from "react";
import lives from "../assets/app/live.json";
import type { AppText } from "../copy";
import type { Locale } from "../locales";
import { clock } from "../shared/format";
import { Spinner } from "./icons";
import { Notice } from "./Notice";
import { runningOf } from "./titles";
import { at, ROW, RUNNING, type Box, type Lives } from "./window";

const LIVES = lives as Lives;
const ENDS = ["first", "second", "third"];
/** 上から何番目に並ぶか。初めと、1つ終わるごとの順。終わった行は一番上へ動く。並びは、アプリの画面の画像と同じ。 */
const ROWS = [
  { slots: [0, 1, 2, 0], end: "third" },
  { slots: [1, 2, 0, 1], end: "second" },
  { slots: [2, 0, 1, 2], end: "first" },
  { slots: [3, 3, 3, 3] },
  { slots: [4, 4, 4, 4] },
];

/** 進行中のセッションだけが並ぶアプリの画面。3つが順に終わって上へ動き、そのたびに通知が出る。 */
export function Running({ locale, app }: { locale: Locale; app: AppText }) {
  const { spinners, times, list } = LIVES[locale].running;
  const [left, top] = list;
  const [sort, types, tests, login] = runningOf(locale);
  const shown = [sort, types, login, tests];
  const screen = (name: string, className?: string, style?: CSSProperties) => (
    <img
      key={name}
      className={className}
      src={`/assets/app/${name}.${locale}.webp`}
      {...RUNNING}
      alt=""
      loading="lazy"
      style={style}
    />
  );
  return (
    <>
      <div className="now">
        {screen("running")}
        {ENDS.map((end, index) => screen(`finished-${index + 1}`, end))}
        <div className="now-rows" style={at(list)}>
          {ROWS.map(({ slots, end }, index) => {
            // 画像と、重ねる所を、この行の左上からの位置にする。
            const lineTop = (slot: number) => top + slot * ROW;
            const inside = ([x, y, width, height]: Box) =>
              at([x - left, y - lineTop(slots[0]), width, height]);
            const steps = slots.map((slot, step) => [`--step-${step}`, `${slot * ROW}px`]);
            return (
              <div
                key={slots.join()}
                className={end}
                style={{ height: ROW, ...Object.fromEntries(steps) } as CSSProperties}
              >
                {screen("running", undefined, { left: -left, top: -lineTop(slots[0]) })}
                <span style={inside(spinners[index])}>
                  <Spinner />
                </span>
                {index < shown.length && (
                  <time data-from={shown[index][2]} style={inside(times[index])}>
                    {clock(shown[index][2])}
                  </time>
                )}
                {end && screen("finished-3", "done", { left: -left, top: -lineTop(slots[3]) })}
              </div>
            );
          })}
        </div>
      </div>
      <Notice title={`${app["status.completed"]} | web-ui`}>{login[1]}</Notice>
      <Notice title={`${app["status.completed"]} | shared-lib`}>{types[1]}</Notice>
      <Notice title={`${app["status.completed"]} | web-ui`}>{sort[1]}</Notice>
    </>
  );
}
