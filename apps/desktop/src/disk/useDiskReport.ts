import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, type DiskReport, type DiskView } from "../api";

/** 調べている間に、進み具合を聞く間隔 */
const PROGRESS_MS = 500;
/** 画面を開いている間、これだけたつごとに調べ直す（分） */
export const REFRESH_MINUTES = 5;
const REFRESH_MS = REFRESH_MINUTES * 60_000;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** 開いたときと、その後は決まった間隔で調べ直す。調べている間は、前回の結果と進み具合を見せる。 */
export function useDiskReport(view: DiskView, onError: (error: unknown) => void) {
  const [report, setReport] = useState<DiskReport>();
  const [renewing, setRenewing] = useState(false);

  const measure = async (signal: AbortSignal) => {
    // 画面を離れた後に届いた失敗は知らせない。
    const tell = (error: unknown) => {
      if (!signal.aborted) onError(error);
    };
    let settled = false;
    const measured = api
      .measure(view)
      .catch(tell)
      .finally(() => {
        settled = true;
      });
    try {
      while (!signal.aborted) {
        const isLast = settled;
        const next = await api.diskReport(view);
        if (signal.aborted) break;
        setReport(next);
        if (isLast && !next.scanning) break;
        await (isLast ? sleep(PROGRESS_MS) : Promise.race([measured, sleep(PROGRESS_MS)]));
      }
    } catch (error) {
      tell(error);
    }
    return null;
  };

  // 画面が見えない間は調べず、見えたときに時間がたっていれば調べる。
  const measurement = useQuery({
    queryKey: ["measure", view],
    queryFn: ({ signal }) => measure(signal),
    gcTime: 0,
    staleTime: REFRESH_MS,
    refetchInterval: REFRESH_MS,
  });

  return {
    report,
    measuring: measurement.isFetching,
    /** 初めて調べていて、見せる結果がまだない */
    loading: measurement.isFetching && report?.measuredAt == null,
    /** 押されて調べ直している。決まった間隔の調べ直しは、見ている人には知らせない。 */
    renewing,
    reload: () => api.diskReport(view).then(setReport),
    measure: () => {
      setRenewing(true);
      void measurement.refetch().finally(() => setRenewing(false));
    },
  };
}
