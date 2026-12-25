/** 行ごとの、パスと補足の長さ（%）。揃いすぎないようにする。 */
const ROWS = [
  [46, 30],
  [34, 26],
  [52, 33],
  [28, 22],
  [41, 29],
  [37, 24],
] as const;

/** 初めて調べている間に、結果と同じ場所へ出す形。進み具合は文で伝えるので、読み上げない。 */
export function Skeleton() {
  return (
    <div className="disk-rows skeleton" aria-hidden>
      {ROWS.map(([path, note]) => (
        <div key={path} className="skeleton-row">
          <div className="disk-icon">
            <Bone width="18px" height="18px" />
          </div>
          <div className="disk-body">
            <Bone width={`${path}%`} />
            <Bone width="58px" />
            <Bone width={`${note}%`} />
            <Bone width="36px" />
            <div className="disk-track" />
            <Bone width="92px" />
          </div>
          <div className="disk-icon">
            <Bone width="18px" height="18px" />
          </div>
        </div>
      ))}
    </div>
  );
}

export function TotalSkeleton() {
  return (
    <div className="disk-sum skeleton skeleton-total" aria-hidden>
      <Bone width="86px" height="20px" />
      <Bone width="180px" />
    </div>
  );
}

function Bone({ width, height = "12px" }: { width: string; height?: string }) {
  return <i className="bone" style={{ width, height }} />;
}
