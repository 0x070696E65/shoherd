import designs from "../../../../presets/icons.json";
import { curve, type Point } from "../shared/curve";
import { wave } from "../shared/sheep";
import { all, isStill, one, onPress, playInView, press, watchVisible } from "./dom";

/** アイコンの設計図。アプリの icon_guide.md と同じ形で、大きさは 24×24 */
type Motion = {
  kind: string;
  x: number;
  y: number;
  amount: number;
  cycles: number;
  phase: number;
};
type Part = { shape: string; ink: string; width: number; points: Point[]; motions: Motion[] };
const DESIGNS: Record<string, Part[]> = designs;

const SIZE = 24;
/** 1秒に何周動かすか */
const PACE = 0.75;
/** 止まった絵にするときの位置 */
const STILL = 0.1;
const INTERVAL = 3200;

function outline({ shape, points }: Part) {
  if (shape === "ellipse") {
    const [from, to] = points;
    const path = new Path2D();
    const [width, height] = [Math.abs(to.x - from.x), Math.abs(to.y - from.y)];
    path.ellipse((from.x + to.x) / 2, (from.y + to.y) / 2, width / 2, height / 2, 0, 0, 7);
    return path;
  }
  if (shape === "blob" || shape === "curve") return new Path2D(curve(points, shape === "blob"));
  const line = points.map(({ x, y }) => `${x} ${y}`).join("L");
  return new Path2D(`M${line}${shape === "polygon" ? "Z" : ""}`);
}

function move(context: CanvasRenderingContext2D, motion: Motion, turn: number) {
  const { kind, x, y, amount, cycles, phase } = motion;
  const now = wave(cycles * turn + phase);
  if (kind === "move") {
    context.translate(x * now, y * now);
    return;
  }
  context.translate(x, y);
  if (kind === "swing") context.rotate((amount * now * Math.PI) / 180);
  else context.scale(1 + amount * now, 1 + amount * now);
  context.translate(-x, -y);
}

/** `canvas` に、`turn` 周目の絵を描く関数を作る。 */
function drawingOf(canvas: HTMLCanvasElement) {
  const context = canvas.getContext("2d");
  const parts = DESIGNS[canvas.dataset.design ?? ""].map((part) => ({
    part,
    path: outline(part),
    // 後ろの動きから先に効かせる。
    motions: part.motions.toReversed(),
  }));
  return (turn: number) => {
    if (!context || canvas.offsetParent === null) return;
    const scale = canvas.width / SIZE;
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, SIZE, SIZE);
    context.lineCap = "round";
    context.lineJoin = "round";
    context.fillStyle = getComputedStyle(canvas).color;
    context.strokeStyle = context.fillStyle;
    for (const { part, path, motions } of parts) {
      context.save();
      for (const motion of motions) move(context, motion, turn);
      context.globalCompositeOperation = part.ink === "erase" ? "destination-out" : "source-over";
      context.lineWidth = part.width;
      if (part.ink === "stroke") context.stroke(path);
      else context.fill(path);
      context.restore();
    }
  };
}

/** メニューバーのアイコンを替える見本。見える所に来てから、選ぶまでは順に替える。 */
export function runIcons() {
  const box = one(".icons");
  const isVisible = watchVisible(box);
  const drawings = all<HTMLCanvasElement>("canvas", box).map(drawingOf);
  const draw = (turn: number) => {
    for (const drawing of drawings) drawing(turn);
  };
  const shown = all(".shown", box);
  const buttons = all(".choices button", box);
  const prompt = one(".prompt", box);
  let current = 0;
  const choose = (index: number) => {
    current = index;
    press(buttons, index);
    for (const [at, picture] of shown.entries()) picture.hidden = at !== index;
    prompt.textContent = buttons[index].dataset.prompt ?? "";
    draw(STILL);
  };
  draw(STILL);

  if (isStill) {
    onPress(buttons, choose);
    return;
  }
  let timer: ReturnType<typeof setInterval> | undefined;
  const start = () => {
    timer = setInterval(() => choose((current + 1) % buttons.length), INTERVAL);
  };
  const cancel = playInView(box, start, () => {
    clearInterval(timer);
    choose(0);
  });
  onPress(buttons, (index) => {
    cancel();
    clearInterval(timer);
    choose(index);
  });
  const tick = (now: number) => {
    if (isVisible()) draw(((now / 1000) * PACE) % 1);
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}
