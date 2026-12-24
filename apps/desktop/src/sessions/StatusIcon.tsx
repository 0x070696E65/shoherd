import type { Status } from "../api";

const SHAPES = {
  working: (
    <>
      <circle cx="12" cy="12" r="9" opacity=".25" />
      <path d="M12 3a9 9 0 0 1 9 9" />
    </>
  ),
  compacting: (
    <>
      {[0, 90, 180, 270].map((angle) => (
        <g key={angle} transform={`rotate(${angle} 12 12)`}>
          <path d="M2 2l6 6M3 8h5V3" />
        </g>
      ))}
    </>
  ),
  limited: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M7 12h10" />
    </>
  ),
  stopped: (
    <>
      <circle cx="12" cy="12" r="9" />
      <rect x="9" y="9" width="6" height="6" fill="currentColor" stroke="none" />
    </>
  ),
  completed: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="m8 12 3 3 5-6" />
    </>
  ),
  waiting: <path d="M5 4h14q2 0 2 2v10q0 2-2 2H9l-6 4V6q0-2 2-2Z" />,
  conflict: <path d="M12 3 22 21H2ZM12 10v4m0 3v.1" />,
  paused: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M10 9v6m4-6v6" />
    </>
  ),
};

const STATUS_SHAPES: Record<Status | "conflict", keyof typeof SHAPES> = {
  running: "working",
  compacting: "compacting",
  waiting: "waiting",
  stalled: "paused",
  limited: "limited",
  orphan: "paused",
  interrupted: "paused",
  stopped: "stopped",
  completed: "completed",
  conflict: "conflict",
};

export function StatusIcon({ status }: { status: Status | "conflict" }) {
  return (
    <svg
      width="15"
      height="15"
      viewBox="0 0 24 24"
      aria-hidden
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {SHAPES[STATUS_SHAPES[status]]}
    </svg>
  );
}
