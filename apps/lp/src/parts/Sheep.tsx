import { useId } from "react";
import { curve, type Point } from "../shared/curve";
import { pose } from "../shared/sheep";

// 形はアプリのアイコンと同じ。
const points = (...values: number[]): Point[] =>
  values.flatMap((x, index) => (index % 2 === 0 ? [{ x, y: values[index + 1] }] : []));
const HEAD = curve(
  points(
    15.66,
    7.55,
    17.7,
    5.93,
    20.43,
    6.93,
    22.23,
    9.27,
    22.75,
    11.8,
    21.68,
    12.96,
    18.88,
    12.37,
    15.59,
    10.91,
  ),
  true,
);
const EAR = curve(
  points(
    16.1,
    6.8,
    16.67,
    7.86,
    16.68,
    8.7,
    16.37,
    9.42,
    15.83,
    10.05,
    15.15,
    10.63,
    14.42,
    11.19,
    14.42,
    11.19,
    14.42,
    11.19,
    14.33,
    10.32,
    14.29,
    9.46,
    14.37,
    8.65,
    14.62,
    7.91,
    15.14,
    7.27,
  ),
  true,
);
/** 毛のふくらみ。中心と半径 */
const WOOL = [
  [2.7, 9, 1.6],
  [4.7, 9.2, 2.6],
  [7.2, 6.5, 2.8],
  [11.5, 6.1, 2.9],
  [15, 7.6, 2.6],
  [14.7, 11.6, 2.7],
  [12.4, 14.2, 2.5],
  [8.9, 14.6, 2.7],
  [5.6, 12.6, 2.8],
];

/** 付け根が `x` で、先を丸めた足。 */
function legOf(x: number, lean: number) {
  const toe = 0.92;
  const ankle = 8.1 - toe;
  const side = [0, 0, 0.5, 0.92].map((down) => ({ x: 1.3 - 0.3 * down, y: ankle * down }));
  const tip = [0, 1, 2, 3, 4].map((step) => {
    const angle = (Math.PI / 8) * step;
    return { x: 1 - toe + toe * Math.cos(angle), y: ankle + toe * Math.sin(angle) };
  });
  const right = [...side, ...tip];
  const outline = [...right, ...right.map((point) => ({ x: -point.x, y: point.y })).toReversed()];
  const [sin, cos] = [Math.sin, Math.cos].map((of) => of((lean * Math.PI) / 180));
  return curve(
    outline.map((point) => ({
      x: Number((x + point.x * cos - point.y * sin).toFixed(3)),
      y: Number((12.6 + point.x * sin + point.y * cos).toFixed(3)),
    })),
    true,
  );
}
const BACK = legOf(6.2, 4);
const FRONT = legOf(13.8, -4);

/** 白から影の色へ。暗い所に置く羊に使う。 */
const SHADE = [
  ["0", "#fff"],
  [".4", "#f6f4fb"],
  ["1", "#a9a4bd"],
];

type Props = {
  className?: string;
  /** 1秒に何周足を動かすか。なければ立ったまま */
  pace?: number;
  /** 動き始めの位置（0〜1）。何匹か並べるときに、足並みがそろわないようにする */
  turn?: number;
  /** 首を下げる角度 */
  nod?: number;
  isShaded?: boolean;
};

export function Sheep({ className = "", pace, turn = 0, nod = 0, isShaded = false }: Props) {
  const id = useId();
  const [body, face, shade] = ["body", "face", "shade"].map((part) => `${id}${part}`);
  const at = pace === undefined ? undefined : pose(turn);
  const tilt = nod === 0 ? undefined : `rotate(${nod} 14.6 9.6)`;
  const area = { maskUnits: "userSpaceOnUse", x: -2, y: 0, width: 28, height: 26 };
  const all = <rect x={-2} width={28} height={26} fill="#fff" />;
  return (
    <svg
      className={`sheep ${className}`}
      viewBox="0 2.6 24 18.4"
      fill={isShaded ? `url(#${shade})` : "currentColor"}
      data-pace={pace}
      data-turn={pace === undefined ? undefined : turn}
      aria-hidden
    >
      <defs>
        {isShaded && (
          <linearGradient id={shade} gradientUnits="userSpaceOnUse" x1={0} y1={3} x2={0} y2={21}>
            {SHADE.map(([offset, color]) => (
              <stop key={offset} offset={offset} stopColor={color} />
            ))}
          </linearGradient>
        )}
        <mask id={body} {...area}>
          {all}
          <g data-part="head" transform={at?.head}>
            <g transform={tilt} fill="#000" stroke="#000">
              <path d={HEAD} strokeWidth={2.1} />
              <path d={EAR} strokeWidth={1.7} />
            </g>
          </g>
        </mask>
        <mask id={face} {...area}>
          {all}
          <path d={EAR} fill="#000" stroke="#000" strokeWidth={1.7} />
          <circle cx={20.1} cy={9.25} r={0.85} fill="#000" />
        </mask>
      </defs>
      <path data-part="back" transform={at?.back} d={BACK} />
      <path data-part="front" transform={at?.front} d={FRONT} />
      <g data-part="body" transform={at?.body}>
        <g mask={`url(#${body})`}>
          <ellipse cx={10} cy={10.4} rx={5.6} ry={4.4} />
          {WOOL.map(([x, y, r]) => (
            <circle key={x} cx={x} cy={y} r={r} />
          ))}
        </g>
        <g data-part="head" transform={at?.head}>
          <g transform={tilt}>
            <g mask={`url(#${face})`}>
              <path d={HEAD} />
            </g>
            <path d={EAR} />
          </g>
        </g>
      </g>
    </svg>
  );
}
