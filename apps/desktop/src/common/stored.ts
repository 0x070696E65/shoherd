import { useCallback, useRef, useState } from "react";

const PREFIX = "capataz.";

export function read(key: string): unknown {
  try {
    return JSON.parse(localStorage.getItem(PREFIX + key) ?? "null");
  } catch {
    return null;
  }
}

export function write(key: string, value: unknown) {
  try {
    localStorage.setItem(PREFIX + key, JSON.stringify(value));
  } catch {
    // 保存できなくても、アプリを開いている間は選んだ状態を保つ。
  }
}

/** 再起動しても残る値。`accept` に当てはまらなければ初期値にする。 */
export function useStored<T>(
  key: string,
  initial: T,
  accept: (value: unknown) => value is T,
): [T, (next: T | ((last: T) => T)) => void] {
  const [value, setValue] = useState<T>(() => {
    const saved = read(key);
    return accept(saved) ? saved : initial;
  });
  // 描画を待たずに続けて変えても、前の変更を落とさない。
  const latest = useRef(value);
  const update = useCallback(
    (next: T | ((last: T) => T)) => {
      latest.current = typeof next === "function" ? (next as (last: T) => T)(latest.current) : next;
      setValue(latest.current);
      write(key, latest.current);
    },
    [key],
  );
  return [value, update];
}

export const oneOf =
  <T extends string>(choices: readonly T[]) =>
  (value: unknown): value is T =>
    choices.includes(value as T);

export const isStrings = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((item) => typeof item === "string");

export const isRecord = (value: unknown): value is Record<string, number> =>
  typeof value === "object" &&
  value !== null &&
  !Array.isArray(value) &&
  Object.values(value).every((item) => typeof item === "number");
