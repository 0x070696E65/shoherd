import type { Locale } from "../locales";

/** アプリの窓の大きさ。画面の画像は、scripts/screens.ts がこの大きさで撮る。 */
export const WINDOW = { width: 1240, height: 780 };

/** 進行中の見本に出す、セッションの一覧の画面の大きさ */
export const RUNNING = { width: 520, height: 600 };
/** その1行の高さ */
export const ROW = 76;
/** 通信の見本に出す、ネットワークの一覧の画面の大きさ */
export const NETWORK = { width: 720, height: 600 };

/** 窓の左上からの位置と大きさ（x、y、幅、高さ） */
export type Box = [number, number, number, number];
export const at = ([left, top, width, height]: Box) => ({ left, top, width, height });
type Live = {
  /** 画面を切り替えるタブ */
  tabs: Box[];
  /** 画像では隠してあり、ページの上で動かす所 */
  spinners: Box[];
  times: Box[];
  bars: Box[];
  /** 進行中の見本で、同じようにページの上で動かす所と、行が並ぶ範囲 */
  running: { spinners: Box[]; times: Box[]; list: Box };
  /** ネットワークの一覧で、1つ目の行の上端の高さ */
  rows: number;
};
export type Lives = Record<Locale, Live>;
