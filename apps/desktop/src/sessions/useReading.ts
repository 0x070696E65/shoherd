import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { sleep } from "../common/clock";

/** 読み直しは一瞬で終わる。押したことが分かるように、これだけはインジケーターを出す。 */
const SPIN_MS = 800;

/** 閉じた後も、これだけの間は内容を残す。開き直したときは、読み直す間も前の内容を見せる。 */
export const KEEP_MS = 10 * 60_000;

/** 開いている間は、一覧と同じ間隔でログを見て、変わっていれば読み直す。 */
export const FOLLOW_MS = 2000;

/** 大きなログは、読むのに時間がかかる。次に読むまで、かかった時間のこれだけ倍は空ける。 */
const REST = 20;

/** `took` ミリ秒かけて読んだ後、次に読むまでの時間 */
export const restAfter = (took: number) => Math.max(FOLLOW_MS, took * REST);

interface Reading {
  /** 読んだ記録の印。次に渡すと、記録が変わったときだけ読む */
  mark: string;
}

/** 読むのにかかった時間（ミリ秒） */
interface Timed {
  took: number;
}

/** 開いている間、記録の変化を追って読み直す。`key` が変わる間は、前の内容を見せる。 */
export function useReading<T extends Reading>(
  key: (string | number | null)[],
  paused: boolean,
  /** `last` は前に読んだもの。変わっていなければ `null` を返す */
  read: (last?: T) => Promise<T | null>,
) {
  const isForced = useRef(false);
  const { data, error, isFetchedAfterMount, refetch } = useQuery({
    queryKey: key,
    gcTime: KEEP_MS,
    refetchOnMount: "always",
    placeholderData: keepPreviousData,
    refetchInterval: ({ state }: { state: { data?: T & Timed } }) =>
      !paused && state.data ? restAfter(state.data.took) : false,
    queryFn: async ({ client, queryKey }): Promise<T & Timed> => {
      const last = client.getQueryData<T & Timed>(queryKey);
      const startedAt = performance.now();
      // 押したときは、記録が変わっていなくても読み直す。
      const reading = await read(isForced.current ? undefined : last);
      return reading ? { ...reading, took: performance.now() - startedAt } : last!;
    },
  });
  const [renewing, setRenewing] = useState(false);
  const renew = async () => {
    setRenewing(true);
    isForced.current = true;
    const fetched = refetch().finally(() => (isForced.current = false));
    await Promise.all([fetched, sleep(SPIN_MS)]);
    setRenewing(false);
  };
  // ひとりでに読み直すときは、何も出さない。
  return { data, error, isBusy: renewing || !isFetchedAfterMount, renew };
}
