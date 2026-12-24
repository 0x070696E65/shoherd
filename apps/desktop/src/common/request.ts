import { QueryClient, useQuery } from "@tanstack/react-query";
import { useId } from "react";

/** Rust 側への頼みごとは、この PC の中で済む。通信の状態を待たず、失敗してもひとりでに頼み直さない。 */
export const requests = new QueryClient({
  defaultOptions: { queries: { networkMode: "always", retry: false, staleTime: Infinity } },
});

/**
 * ダイアログを開いたときに1回だけ頼む。開くたびに新しく調べ、前に開いたときの答えは使わない。
 * 閉じた後に届いた失敗は知らせない。
 */
export function useOnOpen<T>(ask: () => Promise<T>, onError: (error: unknown) => void) {
  const opened = useId();
  const { data } = useQuery({
    queryKey: ["on-open", opened],
    gcTime: 0,
    queryFn: async ({ signal }) => {
      try {
        return await ask();
      } catch (error) {
        if (!signal.aborted) onError(error);
        throw error;
      }
    },
  });
  return data;
}
