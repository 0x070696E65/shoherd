import { useCallback, useEffect, useState } from "react";
import { api, type DiskReport, type DiskView } from "../api";

const INTERVAL = 500;
/** 画面を開いている間、これだけたつごとに調べ直す（分） */
export const REFRESH_MINUTES = 5;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** 開いたときと、その後は決まった間隔で調べ直す。調べている間は、前回の結果と進み具合を見せる。 */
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

  // 画面が見えない間は調べず、見えたときに時間がたっていれば調べる。
  useEffect(() => {
    if (measuring) return;
    const due = Date.now() + REFRESH_MINUTES * 60_000;
    let started = false;
    const check = () => {
      if (started || document.hidden || Date.now() < due) return;
      started = true;
      setRound((last) => last + 1);
    };
    const timer = setInterval(check, 10_000);
    document.addEventListener("visibilitychange", check);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", check);
    };
  }, [measuring]);

  const reload = useCallback(() => api.diskReport(view).then(setReport), [view]);
  const measure = useCallback(() => setRound((last) => last + 1), []);
  return { report, measuring, reload, measure };
}
