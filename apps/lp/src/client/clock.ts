import { clock } from "../shared/format";
import { all } from "./dom";

/** 進行中のセッションの経過時間を、1秒ずつ進める。 */
export function runClocks() {
  const times = all("[data-seconds]").map((element) => ({
    element,
    from: Number(element.dataset.seconds),
  }));
  const start = performance.now();
  setInterval(() => {
    const passed = Math.floor((performance.now() - start) / 1000);
    for (const { element, from } of times) element.textContent = clock(from + passed);
  }, 1000);
}
