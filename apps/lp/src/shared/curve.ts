export type Point = { x: number; y: number };

const round = (value: number) => Math.round(value * 1000) / 1000;

/** 点をすべて通る、なめらかな線。SVG の `d` と `Path2D` の両方で使える。 */
export function curve(points: Point[], isClosed: boolean) {
  const count = points.length;
  const at = (index: number) =>
    points[isClosed ? (index + count) % count : Math.max(0, Math.min(count - 1, index))];
  let path = `M${points[0].x} ${points[0].y}`;
  for (let index = 0; index < (isClosed ? count : count - 1); index++) {
    const [before, from, to, after] = [-1, 0, 1, 2].map((step) => at(index + step));
    const handles = [
      from.x + (to.x - before.x) / 6,
      from.y + (to.y - before.y) / 6,
      to.x - (after.x - from.x) / 6,
      to.y - (after.y - from.y) / 6,
    ];
    path += `C${handles.map(round).join(" ")} ${to.x} ${to.y}`;
  }
  return isClosed ? `${path}Z` : path;
}
