import type { Measured, NetworkRow } from "../api";
import { Divided } from "../common/Divided";
import { formatDuration, formatSize } from "../common/format";
import { useT } from "../common/i18n";
import { Tip } from "../common/Tip";
import { actionFacts, connectionFacts, SIDES, type Fact } from "./network";
import { NetworkContents } from "./NetworkContents";

interface Props {
  session: string;
  row: NetworkRow;
}

/** 押した行の、すぐ下に出す内容。 */
export function NetworkDetail({ session, row }: Props) {
  const t = useT();
  const { measured } = row;
  return (
    <div className="network-detail">
      {/* 1つの値だけでは、移り変わりにならない。 */}
      {measured && measured.series.values.length > 1 && (
        <Graph session={session} row={row} series={measured.series} />
      )}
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
          <dd>
            <Divided items={value} />
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** すべての棒に量を書く数。これより多いと重なるので、いちばん大きい棒だけに書く。 */
const ROOMY = 10;
/** 下に書く時間の数と、その間に入る棒の数。 */
const MAX_TIMES = 8;
const TIME_EVERY = [1, 2, 5, 10, 15, 30];

/** 始めからの時間を横に取り、送信と受信を同じ目盛りの棒で並べる。 */
function Graph({ session, row, series: { step, values } }: Props & Pick<Measured, "series">) {
  const t = useT();
  const time = (second: number) =>
    second < 60 ? t("network.seconds", { count: second }) : formatDuration(second * 1000);
  const names = SIDES.map((side) => t(`network.${side}`));
  const peaks = names.map((_, side) => Math.max(...values.map((amounts) => amounts[side])));
  const most = Math.max(...peaks);
  const every = TIME_EVERY.find((count) => values.length / count <= MAX_TIMES);
  const isDense = values.length > ROOMY;
  return (
    <figure
      className={isDense ? "network-graph dense" : "network-graph"}
      role="img"
      aria-label={t("network.graph")}
    >
      <div>
        {names.map((name) => (
          <span key={name}>{name}</span>
        ))}
      </div>
      {values.map((amounts, index) => {
        const second = index * step;
        return (
          <Tip
            key={second}
            title={step > 1 ? `${time(second)} – ${time(second + step)}` : time(second)}
            body={SIDES.map(
              (side, at) =>
                amounts[at] > 0 && (
                  <section key={side}>
                    <strong>{`${names[at]} ${formatSize(amounts[at])}`}</strong>
                    <NetworkContents session={session} row={row} side={side} max={2} />
                  </section>
                ),
            )}
            className={index * 2 < values.length ? undefined : "late"}
          >
            {amounts.map((size, side) => (
              <span key={names[side]}>
                {size > 0 && (
                  <i style={{ height: `${(size / most) * 100}%` }}>
                    {size === peaks[side] ? (
                      <strong>{formatSize(size)}</strong>
                    ) : (
                      !isDense && <small>{formatSize(size)}</small>
                    )}
                  </i>
                )}
              </span>
            ))}
            {every && index % every === 0 && <time>{time(second)}</time>}
          </Tip>
        );
      })}
    </figure>
  );
}
