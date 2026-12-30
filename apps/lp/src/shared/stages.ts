/** 羊の速さの見本。`pace` は1秒に何周するかで、アプリの羊と同じ値。使用量は、その速さになる値にしている。 */
export type Job = { cpu: string; gpu: string; memory: string } | "done";
type Stage = { pace: number; jobs: Job[] };

export const STAGES: Stage[] = [
  {
    pace: 0.5,
    jobs: [
      { cpu: "8%", gpu: "2%", memory: "400 MB" },
      "done",
      { cpu: "12%", gpu: "3%", memory: "300 MB" },
    ],
  },
  {
    pace: 1.1,
    jobs: [
      { cpu: "164%", gpu: "2%", memory: "900 MB" },
      { cpu: "22%", gpu: "0%", memory: "400 MB" },
      { cpu: "35%", gpu: "64%", memory: "600 MB" },
    ],
  },
  {
    pace: 2.4,
    jobs: [
      { cpu: "96%", gpu: "0%", memory: "1.2 GB" },
      { cpu: "655%", gpu: "2%", memory: "2.4 GB" },
      { cpu: "240%", gpu: "96%", memory: "1.8 GB" },
    ],
  },
  { pace: 0, jobs: ["done", "done", "done"] },
];
