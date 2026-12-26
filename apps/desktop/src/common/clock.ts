import { useSyncExternalStore } from "react";

let now = Date.now();
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | undefined;

function subscribe(listener: () => void) {
  listeners.add(listener);
  now = Date.now();
  timer ??= setInterval(() => {
    now = Date.now();
    for (const notify of listeners) notify();
  }, 1000);
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0) return;
    clearInterval(timer);
    timer = undefined;
  };
}

const stay = () => () => {};

/** 1秒ごとに進む時刻。`ticking` でなければ止まる。どの行も同時に進むよう、タイマーは1つにする。 */
export function useNow(ticking: boolean): number {
  return useSyncExternalStore(ticking ? subscribe : stay, () => now);
}

export const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
