/** 1周で1往復する揺れ。 */
export const wave = (turn: number) => Math.sin(turn * Math.PI * 2);

/** 動かす部分。羊の絵では `data-part` に入れる。 */
export type SheepPart = "back" | "front" | "body" | "head";

const hopOf = (turn: number) => -0.75 * wave(turn);
/** 足の、付け根の高さと傾き。後ろと前で `phase` を変える。 */
const legOf = (turn: number, phase: number) => ({
  y: hopOf(turn) + 0.45 * wave(turn + phase + 0.25),
  angle: 16 * wave(turn + phase),
});
const PHASES = { back: 0.25, front: 0.75 };

/** 足の動きの `turn` 周目での姿勢。値はアプリの sheep.rs と同じ。0 は、立ったままの姿勢と同じになる。 */
export function pose(turn: number): Record<SheepPart, string> {
  const leg = (x: number, phase: number) => {
    const { y, angle } = legOf(turn, phase);
    return `translate(0 ${y.toFixed(3)}) rotate(${angle.toFixed(3)} ${x} 12.6)`;
  };
  return {
    back: leg(6.2, PHASES.back),
    front: leg(13.8, PHASES.front),
    body: `translate(0 ${hopOf(turn).toFixed(3)})`,
    head: `rotate(${(2 * wave(turn + 0.1)).toFixed(3)} 15.5 9)`,
  };
}

/** 低いほうの足の先が、立っている所より下に出る深さ。 */
export function sinkOf(turn: number) {
  const depths = Object.values(PHASES).map((phase) => {
    const { y, angle } = legOf(turn, phase);
    return y - 7.4 * (1 - Math.cos((angle * Math.PI) / 180));
  });
  return Math.max(0, ...depths);
}
