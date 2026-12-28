/** 1周で1往復する揺れ。 */
export const wave = (turn: number) => Math.sin(turn * Math.PI * 2);

/** 動かす部分。羊の絵では `data-part` に入れる。 */
export type SheepPart = "back" | "front" | "body" | "head";

/** 足の動きの `turn` 周目での姿勢。値はアプリの sheep.rs と同じ。0 は、立ったままの姿勢と同じになる。 */
export function pose(turn: number): Record<SheepPart, string> {
  const hop = -0.75 * wave(turn);
  const leg = (x: number, phase: number) =>
    `translate(0 ${(hop + 0.45 * wave(turn + phase + 0.25)).toFixed(3)}) rotate(${(16 * wave(turn + phase)).toFixed(3)} ${x} 12.6)`;
  return {
    back: leg(6.2, 0.25),
    front: leg(13.8, 0.75),
    body: `translate(0 ${hop.toFixed(3)})`,
    head: `rotate(${(2 * wave(turn + 0.1)).toFixed(3)} 15.5 9)`,
  };
}
