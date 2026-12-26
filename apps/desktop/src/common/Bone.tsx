/** 読み込み中に、結果の代わりに置く形。 */
export function Bone({ width, height = "12px" }: { width: string; height?: string }) {
  return <i className="bone" style={{ width, height }} />;
}
