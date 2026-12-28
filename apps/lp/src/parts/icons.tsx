import type { ReactNode, SVGProps } from "react";

type Props = SVGProps<SVGSVGElement> & { children: ReactNode };
const Icon = (props: Props) => <svg viewBox="0 0 24 24" aria-hidden {...props} />;
const Line = (props: Props) => (
  <Icon
    fill="none"
    stroke="currentColor"
    strokeWidth={1.7}
    strokeLinecap="round"
    strokeLinejoin="round"
    {...props}
  />
);

export const Apple = () => (
  <Icon className="icon" fill="currentColor">
    <path d="M17.05 20.28c-.98.95-2.05.8-3.08.35-1.09-.46-2.09-.48-3.24 0-1.44.62-2.2.44-3.06-.35C2.79 15.25 3.51 7.59 9.05 7.31c1.35.07 2.29.74 3.08.8 1.18-.24 2.31-.93 3.57-.84 1.51.12 2.65.72 3.4 1.8-3.12 1.87-2.38 5.98.48 7.13-.57 1.5-1.31 2.99-2.54 4.09zM12.03 7.25c-.15-2.23 1.66-4.07 3.74-4.25.29 2.58-2.34 4.5-3.74 4.25z" />
  </Icon>
);
export const GitHub = () => (
  <Icon className="icon" fill="currentColor">
    <path d="M12 .3a12 12 0 0 0-3.8 23.4c.6.1.8-.3.8-.6v-2.1c-3.3.7-4-1.6-4-1.6-.6-1.4-1.4-1.8-1.4-1.8-1-.7.1-.7.1-.7 1.2.1 1.9 1.2 1.9 1.2 1 1.8 2.8 1.3 3.5 1 .1-.8.4-1.3.7-1.6-2.7-.3-5.5-1.3-5.5-5.9 0-1.3.5-2.4 1.2-3.2 0-.4-.5-1.6.2-3.2 0 0 1-.3 3.3 1.2a11.5 11.5 0 0 1 6 0c2.3-1.5 3.3-1.2 3.3-1.2.7 1.6.2 2.8.1 3.2.8.8 1.2 1.9 1.2 3.2 0 4.6-2.8 5.6-5.5 5.9.5.4.9 1.1.9 2.2v3.3c0 .3.2.7.8.6A12 12 0 0 0 12 .3" />
  </Icon>
);
export const Globe = () => (
  <Line className="icon">
    <circle cx={12} cy={12} r={9} />
    <path d="M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18" />
  </Line>
);
export const Bin = () => (
  <Line className="icon">
    <path d="M4 6.5h16M9 6.5V4h6v2.5M6 6.5 7 20h10l1-13.5M10 10.5v6M14 10.5v6" />
  </Line>
);
export const Play = () => (
  <Icon className="icon" fill="currentColor">
    <path d="M7 4.5v15l13-7.5z" />
  </Icon>
);
export const Spinner = () => (
  <Line className="spinner" viewBox="0 0 16 16">
    <circle cx={8} cy={8} r={6} strokeOpacity={0.25} />
    <path d="M8 2a6 6 0 0 1 6 6" />
  </Line>
);
export const Check = () => (
  <Line className="check" viewBox="0 0 16 16" strokeWidth={1.5}>
    <circle cx={8} cy={8} r={6} />
    <path d="m5.4 8.2 1.8 1.8 3.4-3.7" />
  </Line>
);

export const Bubble = () => (
  <Line strokeWidth={2}>
    <path d="M5 4h14q2 0 2 2v10q0 2-2 2H9l-6 4V6q0-2 2-2Z" />
  </Line>
);
export const Folder = () => (
  <Line strokeWidth={2}>
    <path d="M3 19V6q0-2 2-2h4l2.5 3H19q2 0 2 2v8q0 2-2 2Z" />
  </Line>
);

/** メニューバーの右端に並ぶもの。 */
export const MenuBarEnd = () => (
  <>
    <Line className="wifi" viewBox="0 0 24 18" strokeWidth={2.6}>
      <path d="M2 6.4a14.4 14.4 0 0 1 20 0M5.6 10.3a9.2 9.2 0 0 1 12.8 0" />
      <circle cx={12} cy={14.6} r={1.5} fill="currentColor" stroke="none" />
    </Line>
    <Icon className="battery" viewBox="0 0 30 15" fill="currentColor">
      <rect
        x={0.9}
        y={0.9}
        width={24.6}
        height={13.2}
        rx={4}
        fill="none"
        stroke="currentColor"
        strokeOpacity={0.55}
        strokeWidth={1.5}
      />
      <rect x={3} y={3} width={17} height={9} rx={2.2} />
      <path d="M27.3 5v5c1-.4 1.7-1.3 1.7-2.5S28.3 5.4 27.3 5z" fillOpacity={0.55} />
    </Icon>
    <time>9:41</time>
  </>
);
