import { clock } from "../shared/format";
import { all, isStill, one, onPress, playInView, press } from "./dom";

/**
 * 1つの見本を見せる時間。demos.css の線の動きと同じ長さにする。
 * 続きがあるように見せるため、どの見本も、動いている途中で次に替わる長さにしてある。
 */
const STAY = 5000;
const TICK = 100;
/** 見本を並べずに、1つずつ切り替える幅。home.css と同じにする */
const isWide = matchMedia("(min-width: 1000px)");

/** 会話が増える時間と、いっぱいになってから圧縮が終わり、また増え始めるまでの区切り（ミリ秒） */
const GROW = { wait: 300, duration: 2000, steps: 7 };
const COMPACT = { start: 2500, shrink: 2900, end: 3400, again: 4100 };
/** 圧縮したあとに残る会話の割合と、会話をまとめた要約の大きさ */
const REST = 0.1;
const SUMMARY = "1.2k";

const ease = (value: number) => value * value * (3 - 2 * value);
const between = (value: number, from: number, to: number) =>
  Math.min(Math.max((value - from) / (to - from), 0), 1);

/**
 * 会話が1往復するごとに、段を付けて積み上がるメッセージ。いっぱいになると圧縮され、また積み上がる。
 * `rewind` は、積み上がる前の形に戻す。
 */
function preparePile() {
  const parts = one(".pile-parts");
  const block = one(":scope > :last-child", parts);
  const count = one("span", block);
  const summary = one(":scope > :nth-child(3) span", parts);
  const [total, first] = [parseFloat(count.textContent), summary.textContent];
  let passed = 0;
  let last = 0;
  let base = 0;
  let frame = 0;
  const grownAt = (time: number) => {
    if (time > COMPACT.shrink) {
      return 1 - (1 - REST) * ease(between(time, COMPACT.shrink, COMPACT.end));
    }
    const step = between(time, GROW.wait, GROW.wait + GROW.duration) * GROW.steps;
    const whole = Math.floor(step);
    const grown = (whole + ease(Math.min((step - whole) * 2.2, 1))) / GROW.steps;
    return base + (1 - base) * Math.min(grown, 1);
  };
  const show = () => {
    const grown = grownAt(passed);
    block.style.setProperty("--grown", String(grown));
    count.textContent = `${(total * grown).toFixed(grown === 1 ? 0 : 1)}k`;
    const isDone = passed >= COMPACT.end;
    parts.classList.toggle("is-compacting", passed >= COMPACT.start && !isDone);
    parts.classList.toggle("is-compacted", isDone);
    if (isDone) summary.textContent = SUMMARY;
  };
  const tick = (now: number) => {
    // 隠れていたタブに戻ったときに、一気に進めない。
    passed += Math.min(now - last, TICK);
    last = now;
    if (passed >= COMPACT.again) {
      passed = GROW.wait;
      base = REST;
    }
    show();
    frame = requestAnimationFrame(tick);
  };
  const rewind = () => {
    cancelAnimationFrame(frame);
    passed = 0;
    base = 0;
    summary.textContent = first;
    show();
  };
  const start = () => {
    rewind();
    last = performance.now();
    frame = requestAnimationFrame(tick);
  };
  return { start, rewind };
}

/** 進行中のセッションの経過時間。終わった画面の時間と合うように、見本が始まってから進める。 */
function prepareTimes() {
  const times = all(".now time");
  let timer: ReturnType<typeof setInterval> | undefined;
  let passed = 0;
  const show = () => {
    for (const time of times) time.textContent = clock(Number(time.dataset.from) + passed);
  };
  const rewind = () => {
    clearInterval(timer);
    passed = 0;
    show();
  };
  const start = () => {
    rewind();
    timer = setInterval(() => {
      passed++;
      show();
    }, 1000);
  };
  return { start, rewind };
}

/** 確認できることの一覧。見える所に来た見本を、初めから動かす。広い画面では、順に切り替える。選ぶと、その見本から続ける。 */
export function runLooks() {
  const box = one(".looks");
  const items = all(":scope > li", box);
  const buttons = all(".look-words button", box);
  let current = 0;
  const select = (index: number) => {
    current = index;
    press(buttons, index);
    for (const [at, item] of items.entries()) {
      item.classList.toggle("on", at === index || !isWide.matches);
    }
  };
  select(0);
  if (isStill) {
    isWide.addEventListener("change", () => select(current));
    onPress(buttons, select);
    return;
  }

  const motions = [prepareTimes(), preparePile()];
  const looks = items.map((item, index) => ({
    item,
    isInView: false,
    shown: 0,
    motion: motions.at(index),
  }));
  const rewind = (index: number) => {
    const { item, motion } = looks[index];
    item.classList.remove("on");
    item.classList.add("is-waiting");
    // 大きさを調べると、外したことがすぐに反映され、動きが初めに戻る。
    item.getBoundingClientRect();
    motion?.rewind();
  };
  const start = (index: number) => {
    if (isWide.matches) for (const at of looks.keys()) rewind(at);
    else rewind(index);
    select(index);
    looks[index].shown = 0;
    looks[index].item.classList.remove("is-waiting");
    looks[index].motion?.start();
  };
  box.classList.add("is-auto");
  for (const [index, look] of looks.entries()) {
    rewind(index);
    playInView(
      one(".look-scene", look.item),
      () => {
        look.isInView = true;
        if (index === current || !isWide.matches) start(index);
      },
      () => {
        look.isInView = false;
        rewind(index);
        select(0);
      },
    );
  }
  select(0);
  isWide.addEventListener("change", () => {
    for (const index of looks.keys()) rewind(index);
    select(current);
    for (const [index, { isInView }] of looks.entries()) {
      if (isInView && (index === current || !isWide.matches)) start(index);
    }
  });
  onPress(buttons, start);
  setInterval(() => {
    // 並べて見せるときは、ひと続きで終わる進行中の見本だけを、初めから繰り返す。ほかの見本は、動きが繰り返す。
    const index = isWide.matches ? current : 0;
    const look = looks[index];
    if (!look.isInView || document.hidden) return;
    look.shown += TICK;
    if (look.shown >= STAY) start(isWide.matches ? (index + 1) % looks.length : index);
  }, TICK);
}
