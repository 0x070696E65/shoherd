import { STAGES, type Job } from "../shared/stages";
import { all, isStill, one, onPress, playInView, press } from "./dom";
import { setPace } from "./flock";

/** 段階を切り替える間隔。demos.css の棒の動きと同じ長さにする */
const INTERVAL = 2100;
/** 黄色で強調する使用量。アプリの初めの設定と同じ */
const HIGH_CPU = 80;
const HIGH_GPU = 50;
const HIGH_MEMORY = 2;

function showJob(row: Element, job: Job) {
  const isDone = job === "done";
  const { cpu, gpu, memory } = isDone ? { cpu: "", gpu: "", memory: "" } : job;
  row.classList.toggle("is-done", isDone);
  const cells = [
    { cell: one(".cpu", row), text: cpu, isHigh: parseFloat(cpu) >= HIGH_CPU },
    { cell: one(".gpu", row), text: gpu, isHigh: parseFloat(gpu) >= HIGH_GPU },
    {
      cell: one(".memory", row),
      text: memory,
      isHigh: memory.endsWith("GB") && parseFloat(memory) >= HIGH_MEMORY,
    },
  ];
  for (const { cell, text, isHigh } of cells) {
    cell.textContent = text;
    cell.classList.toggle("is-high", isHigh);
  }
}

/** 忙しさの段階を切り替える。見える所に来てから、選ぶまでは順に進む。 */
export function runLoad() {
  const box = one(".load");
  const sheep: Element = one(".sheep", box);
  const rows = all(".job", box);
  const buttons = all(".stages button", box);
  let current = 0;
  const show = (index: number) => {
    current = index;
    const { pace, jobs } = STAGES[index];
    setPace(sheep, pace);
    box.classList.toggle("is-done", pace === 0);
    press(buttons, index);
    for (const [at, row] of rows.entries()) showJob(row, jobs[at]);
  };
  show(0);
  if (isStill) {
    onPress(buttons, show);
    return;
  }
  let timer: ReturnType<typeof setInterval> | undefined;
  const stop = () => {
    clearInterval(timer);
    box.classList.remove("is-auto");
  };
  const start = () => {
    box.classList.add("is-auto");
    timer = setInterval(() => show((current + 1) % STAGES.length), INTERVAL);
  };
  // `.load` は、中身を `.panel` に並べるだけで、自分の大きさを持たない。
  const cancel = playInView(one(".panel"), start, () => {
    stop();
    show(0);
  });
  onPress(buttons, (index) => {
    cancel();
    stop();
    show(index);
  });
}
