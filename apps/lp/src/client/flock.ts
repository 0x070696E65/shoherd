import { pose, type SheepPart } from "../shared/sheep";
import { all, isStill, watchVisible } from "./dom";

type Moving = {
  /** 1秒に何周足を動かすか */
  pace: number;
  /** 今の周を終えたら止まる */
  isStopping: boolean;
  /** 今の周のどこか（0〜1） */
  turn: number;
  isVisible: () => boolean;
  parts: [SVGElement, SheepPart][];
};

const flock = new Map<Element, Moving>();

function step(sheep: Moving, seconds: number) {
  if (sheep.pace === 0 || !sheep.isVisible()) return;
  sheep.turn += seconds * sheep.pace;
  if (sheep.turn >= 1) {
    sheep.turn = sheep.isStopping ? 0 : sheep.turn % 1;
    if (sheep.isStopping) sheep.pace = 0;
  }
  const at = pose(sheep.turn);
  for (const [part, name] of sheep.parts) part.setAttribute("transform", at[name]);
}

/** ページの羊を歩かせる。 */
export function walk() {
  for (const picture of all<SVGElement>(".sheep[data-pace]")) {
    flock.set(picture, {
      pace: Number(picture.dataset.pace),
      isStopping: false,
      turn: Number(picture.dataset.turn),
      isVisible: watchVisible(picture),
      parts: all<SVGElement>("[data-part]", picture).map((part) => [
        part,
        part.dataset.part as SheepPart,
      ]),
    });
  }
  if (isStill) return;
  let last = performance.now();
  const tick = (now: number) => {
    // 隠れていたタブに戻ったときに、一気に進めない。
    const seconds = Math.min((now - last) / 1000, 0.1);
    last = now;
    for (const sheep of flock.values()) step(sheep, seconds);
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

/** 羊の速さを変える。0 なら、足をそろえてから止まる。 */
export function setPace(picture: Element, pace: number) {
  const sheep = flock.get(picture);
  if (!sheep) return;
  sheep.isStopping = pace === 0;
  if (pace > 0) sheep.pace = pace;
}
