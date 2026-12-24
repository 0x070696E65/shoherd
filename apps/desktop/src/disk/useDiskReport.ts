import { useCallback, useEffect, useState } from "react";
import { api, type DiskReport, type DiskView } from "../api";

const INTERVAL = 500;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** 開いたときに調べ直す。調べている間は、前回の結果と進み具合を見せる。 */
export function useDiskReport(view: DiskView, onError: (error: unknown) => void) {
  const [report, setReport] = useState<DiskReport>();
  const [measuring, setMeasuring] = useState(true);
  const [round, setRound] = useState(0);

  useEffect(() => {
    let current = true;
    const run = async () => {
      setMeasuring(true);
      let settled = false;
      const measured = api
        .measure(view)
        .catch((error) => current && onError(error))
        .finally(() => {
          settled = true;
        });
      while (current) {
        const isLast = settled;
        const next = await api.diskReport(view);
        if (!current) return;
        setReport(next);
        if (isLast && !next.scanning) break;
        await (isLast ? sleep(INTERVAL) : Promise.race([measured, sleep(INTERVAL)]));
      }
      if (current) setMeasuring(false);
    };
    run().catch((error) => {
      if (!current) return;
      setMeasuring(false);
      onError(error);
    });
    return () => {
      current = false;
    };
    // onError は知らせるだけなので、変わっても調べ直さない。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, round]);

  const reload = useCallback(() => api.diskReport(view).then(setReport), [view]);
  const measure = useCallback(() => setRound((last) => last + 1), []);
  return { report, measuring, reload, measure };
}
