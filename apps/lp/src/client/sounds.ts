import presets from "../../../../presets/sounds.json";
import { all, isStill, one, onPress, playInView, press } from "./dom";

/** 音の設計図。アプリの tone.rs と同じ形と計算 */
type Note = {
  wave: string;
  frequency: number;
  endFrequency: number;
  start: number;
  duration: number;
  attack: number;
  volume: number;
};
/** 並びは文言の順と同じ */
const DESIGNS: Note[][] = [presets.xylophone, presets.bell, presets.fanfare];

const RATE = 44_100;
/** 音の大きさの上限。1 が最大 */
const PEAK = 0.35;
const BARS = 44;

const SHAPES: Record<string, (turn: number) => number> = {
  sine: (turn) => Math.sin(turn * Math.PI * 2),
  triangle: (turn) => 1 - 4 * Math.abs(turn - 0.5),
  square: (turn) => (turn < 0.5 ? 1 : -1),
};
const peakOf = (samples: Float32Array) =>
  samples.reduce((peak, sample) => Math.max(peak, Math.abs(sample)), 0);

function add(samples: Float32Array, note: Note) {
  const { frequency, endFrequency, start, duration, attack, volume } = note;
  const from = Math.floor(start * RATE);
  const count = Math.floor(duration * RATE);
  let turn = 0;
  for (let index = 0; index < count; index++) {
    const time = index / RATE;
    const progress = time / duration;
    turn = (turn + (frequency * (endFrequency / frequency) ** progress) / RATE) % 1;
    const fade = Math.exp(-4 * progress) * Math.min((1 - progress) / 0.05, 1);
    samples[from + index] += SHAPES[note.wave](turn) * volume * Math.min(time / attack, 1) * fade;
  }
}

function soundOf(notes: Note[]) {
  const seconds = Math.max(...notes.map(({ start, duration }) => start + duration));
  const samples = new Float32Array(Math.ceil(seconds * RATE));
  for (const note of notes) add(samples, note);
  const peak = peakOf(samples);
  const sound = samples.map((sample) => (sample / peak) * PEAK);
  const width = sound.length / BARS;
  const bars = Array.from({ length: BARS }, (_, index) => {
    const part = sound.subarray(Math.floor(index * width), Math.floor((index + 1) * width));
    return peakOf(part) / PEAK;
  });
  return { samples: sound, bars, seconds };
}

/** 波形を描く。`progress` より後は薄くする。 */
function drawBars(canvas: HTMLCanvasElement, bars: number[], progress: number) {
  const context = canvas.getContext("2d");
  if (!context) return;
  const { clientWidth: width, clientHeight: height } = canvas;
  canvas.width = width * devicePixelRatio;
  canvas.height = height * devicePixelRatio;
  context.scale(devicePixelRatio, devicePixelRatio);
  const step = width / BARS;
  for (const [index, bar] of bars.entries()) {
    const tall = Math.max(5, bar ** 0.7 * height);
    context.fillStyle = index / BARS <= progress ? "#fff" : "#ffffff59";
    context.beginPath();
    context.roundRect((index + 0.2) * step, (height - tall) / 2, step * 0.6, tall, step * 0.3);
    context.fill();
  }
}

/** 完了の音の見本。見える所に来てから押すまでは、音を出さずに通知と波形だけを繰り返す。押すと鳴らし、波形を進める。 */
export function runSounds() {
  const box = one(".sounds");
  const [canvas] = all<HTMLCanvasElement>("canvas", box);
  const buttons = all(".prompts button", box);
  const sounds = DESIGNS.map(soundOf);
  let current = 0;
  let audio: AudioContext | undefined;
  let playing: { source: AudioBufferSourceNode; from: number } | undefined;

  const draw = () => {
    const { bars, seconds } = sounds[current];
    const progress = audio && playing ? (audio.currentTime - playing.from) / seconds : 1;
    if (progress >= 1) playing = undefined;
    drawBars(canvas, bars, progress);
    if (playing) requestAnimationFrame(draw);
  };
  const setAuto = (isAuto: boolean) => box.classList.toggle("is-auto", isAuto);
  const cancel = isStill
    ? undefined
    : playInView(
        box,
        () => setAuto(true),
        () => setAuto(false),
      );
  const play = (index: number) => {
    cancel?.();
    setAuto(false);
    current = index;
    press(buttons, index);
    // 音は、押されてからでないと鳴らせない。
    audio ??= new AudioContext();
    void audio.resume();
    playing?.source.stop();
    const { samples } = sounds[index];
    const buffer = audio.createBuffer(1, samples.length, RATE);
    buffer.copyToChannel(samples, 0);
    const source = audio.createBufferSource();
    source.buffer = buffer;
    source.connect(audio.destination);
    source.start();
    const isDrawing = playing !== undefined;
    playing = { source, from: audio.currentTime };
    if (!isDrawing) draw();
  };
  onPress(buttons, play);
  draw();
  addEventListener("resize", draw);
}
