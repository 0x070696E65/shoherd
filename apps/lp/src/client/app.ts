import { all, isStill, one, onPress, playInView, press } from "./dom";

/** 画面を切り替える間隔 */
const INTERVAL = 3600;
/** CPU、GPU、メモリのグラフの、真ん中の高さと揺れの幅（%） */
const USAGES = [
  { middle: 52, swing: 34 },
  { middle: 58, swing: 26 },
  { middle: 62, swing: 12 },
];

/** 使用量のグラフ。1秒ごとに左へ流す。 */
function runUsage(box: Element, { middle, swing }: (typeof USAGES)[number]) {
  const bars = all(":scope > i", box);
  let phase = 0;
  const next = () => {
    phase += 0.55;
    const level = middle + swing * (0.6 * Math.sin(phase) + 0.4 * (Math.random() * 2 - 1));
    return Math.max(level, 8);
  };
  const levels = bars.map(next);
  const draw = () => {
    for (const [index, bar] of bars.entries()) bar.style.height = `${levels[index]}%`;
  };
  draw();
  if (isStill) return;
  setInterval(() => {
    levels.shift();
    levels.push(next());
    draw();
  }, 1000);
}

/** 先頭のアプリの窓。タブを押すと画面が替わる。触らなければ、見える所に来てから、ひと回りだけ自動で替わる。 */
export function runApp() {
  const box = one(".app");
  for (const [index, usage] of all(".usage-bars", box).entries()) runUsage(usage, USAGES[index]);

  const screens = all(".screen", box);
  const tabs = all(".tab", box);
  const show = (index: number) => {
    press(tabs, index);
    for (const [at, screen] of screens.entries()) screen.classList.toggle("on", at === index);
  };
  if (isStill) {
    onPress(tabs, show);
    return;
  }
  let timer: ReturnType<typeof setInterval> | undefined;
  const start = () => {
    let step = 0;
    timer = setInterval(() => {
      step++;
      show(step % screens.length);
      if (step === screens.length) clearInterval(timer);
    }, INTERVAL);
  };
  const cancel = playInView(box, start, () => {
    clearInterval(timer);
    show(0);
  });
  const stop = () => {
    cancel();
    clearInterval(timer);
  };
  box.addEventListener("pointerenter", stop);
  onPress(tabs, (index) => {
    stop();
    show(index);
  });
}
