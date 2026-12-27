import type { Measured, NetworkRow } from "../api";
import { formatSize } from "../common/format";
import { useT } from "../common/i18n";
import { actionFacts, connectionFacts, type Fact } from "./network";

/** 短い通信でも、棒が太くなりすぎないようにする数。 */
const MIN_BARS = 24;
const [WIDTH, HALF] = [600, 36];

/** 押した行の、すぐ下に出す内容。 */
export function NetworkDetail({ row }: { row: NetworkRow }) {
  const t = useT();
  const { measured } = row;
  return (
    <div className="network-detail">
      {/* 1つの値だけでは、移り変わりにならない。 */}
      {measured && measured.series.values.length > 1 && <Graph series={measured.series} />}
      <div className="network-facts">
        {measured ? (
          <Facts facts={connectionFacts(measured, row.action.kind, t)} />
        ) : (
          <p>{t("network.unmeasured")}</p>
        )}
        <Facts facts={actionFacts(row, t)} />
      </div>
    </div>
  );
}

function Facts({ facts }: { facts: Fact[] }) {
  const t = useT();
  return (
    <dl>
      {facts.map(([name, value]) => (
        <div key={name}>
          <dt>{t(name)}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** 上に送信、下に受信を描く。量が大きく違うので、それぞれの最大に合わせ、最大の値を添える。 */
function Graph({ series: { step, values } }: { series: Measured["series"] }) {
  const t = useT();
  const width = WIDTH / Math.max(MIN_BARS, values.length);
  const draw = (side: 0 | 1) => {
    const most = Math.max(...values.map((value) => value[side]), 1);
    const bars = values.map((value, index) => {
      const height = value[side] && Math.max(1, (value[side] / most) * HALF);
      const top = side === 0 ? HALF - height : HALF + 2;
      return `M${index * width + 1} ${top}h${width - 2}v${height}h${2 - width}z`;
    });
    return { path: bars.join(""), most: t("network.peak", { size: formatSize(most) }) };
  };
  const [sent, received] = [draw(0), draw(1)];
  return (
    <figure>
      <figcaption>
        <span className="sent">
          {t("network.sent")} {sent.most}
        </span>
        <span className="received">
          {t("network.received")} {received.most}
        </span>
        <span>{t("network.step", { count: step })}</span>
      </figcaption>
      <svg
        viewBox={`0 0 ${WIDTH} ${HALF * 2 + 2}`}
        preserveAspectRatio="none"
        role="img"
        aria-label={t("network.graph")}
      >
        <path className="axis" d={`M0 ${HALF + 1}h${WIDTH}`} />
        <path className="sent" d={sent.path} />
        <path className="received" d={received.path} />
      </svg>
    </figure>
  );
}
