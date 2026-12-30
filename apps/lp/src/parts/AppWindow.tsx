import type { CSSProperties } from "react";
import lives from "../assets/app/live.json";
import type { AppText } from "../copy";
import type { Locale } from "../locales";
import { clock } from "../shared/format";
import { Spinner } from "./icons";
import { Sheep } from "./Sheep";
import { runningOf } from "./titles";
import { at, WINDOW, type Lives } from "./window";

const LIVES = lives as Lives;
const SCREENS = ["sessions", "history", "memory", "storage"] as const;
/** 使用量のグラフの棒の数。アプリと同じ */
const BARS = Array.from({ length: 15 }, (_, index) => index);
/** 窓の上を歩く羊。速さと、動き始めの位置を変える */
const FLOCK = [
  { x: 96, pace: 0.5, turn: 0.5 },
  { x: 322, pace: 1.5, turn: 0.1 },
  { x: 604, pace: 0.8, turn: 0.2 },
  { x: 838, pace: 2.3, turn: 0.7 },
  { x: 1062, pace: 1.1, turn: 0.4 },
];

type ScreenProps = { name: (typeof SCREENS)[number]; locale: Locale; alt?: string };
const Screen = ({ name, locale, alt = "" }: ScreenProps) => (
  <img
    src={`/assets/app/${name}.${locale}.webp`}
    {...WINDOW}
    alt={alt}
    {...(alt && name === "sessions" ? { fetchPriority: "high" } : { loading: "lazy" })}
  />
);

type Props = { locale: Locale; app: AppText; title: string };

/** 先頭に出すアプリの窓。画面の切り替えと、画像に重ねた所の動きは client/app.ts と client/clock.ts が付ける。 */
export function AppWindow({ locale, app, title }: Props) {
  const { tabs, spinners, times, bars } = LIVES[locale];
  const running = runningOf(locale);
  return (
    <div className="app">
      <div className="screen on">
        <Screen name="sessions" locale={locale} alt={title.replaceAll("|", "")} />
        {spinners.map((box) => (
          <span key={box.join()} style={at(box)}>
            <Spinner />
          </span>
        ))}
        {times.map((box, index) => (
          <time key={box.join()} data-seconds={running[index][2]} style={at(box)}>
            {clock(running[index][2])}
          </time>
        ))}
        {bars.map((box) => (
          <span key={box.join()} className="usage-bars" style={at(box)}>
            {BARS.map((bar) => (
              <i key={bar} />
            ))}
          </span>
        ))}
      </div>
      {SCREENS.slice(1).map((name) => (
        <div key={name} className="screen">
          <Screen name={name} locale={locale} alt={app[`nav.${name}`]} />
        </div>
      ))}
      {SCREENS.map((name, index) => (
        <button
          key={name}
          type="button"
          className="tab"
          aria-label={app[`nav.${name}`]}
          aria-pressed={index === 0}
          style={at(tabs[index])}
        />
      ))}
      <div className="flock">
        {FLOCK.map(({ x, pace, turn }) => (
          <span key={x} style={{ "--x": `${x}px` } as CSSProperties}>
            <Sheep pace={pace} turn={turn} isGrounded />
          </span>
        ))}
      </div>
    </div>
  );
}
