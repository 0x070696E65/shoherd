import type { CSSProperties } from "react";

// 通信の量は、アプリの画面の画像と同じ。
const HOSTS = [
  ["api.anthropic.com", "98 KB"],
  ["github.com", "48 KB"],
  ["mcp.example.com", "18 KB"],
  ["www.example.org", "43 KB"],
];
/** 羊から出る線の始まりと、相手ごとの線の終わりの高さ */
const START = 266;
const endOf = (index: number) => 86 + index * 120;
const lineTo = (y: number) => `M0 ${START}C150 ${START} 170 ${y} 330 ${y}`;

/** 羊から通信の相手へ伸びる線。点が、送るほうと受け取るほうに流れる。 */
export const Connections = () => (
  <>
    <svg className="lines" viewBox="0 0 330 540" preserveAspectRatio="none" aria-hidden>
      {HOSTS.map(([host], index) => {
        const isSending = index % 2 === 1;
        return (
          <g key={host}>
            <path d={lineTo(endOf(index))} />
            <path className="data" d="M0 0h.01">
              <animateMotion
                dur={`${2.2 + index * 0.5}s`}
                repeatCount="indefinite"
                keyPoints={isSending ? "0;1" : "1;0"}
                keyTimes="0;1"
                path={lineTo(endOf(index))}
              />
            </path>
          </g>
        );
      })}
    </svg>
    <ul className="hosts">
      {HOSTS.map(([host, amount], index) => (
        <li key={host} style={{ "--y": `${endOf(index)}px` } as CSSProperties}>
          <b>{host}</b>
          <span>{amount}</span>
        </li>
      ))}
    </ul>
  </>
);
