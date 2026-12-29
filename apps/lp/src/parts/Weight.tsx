import type { Copy } from "../copy";
import { MAC, MEMORY } from "../shared/memory";
import { Sheep } from "./Sheep";

/** 使うメモリの量と、Mac のメモリ全体に占める割合。 */
export const Weight = ({ weight }: { weight: Copy["weight"] }) => (
  <div className="weight">
    <p className="amount">
      {weight.about} <b>{MEMORY.closed}</b> {weight.unit}
    </p>
    <div className="whole">
      <Sheep pace={0.5} isGrounded />
      <i style={{ width: `${(MEMORY.closed / MAC) * 100}%` }} />
    </div>
    <p className="names">
      <b>ShoHerd</b>
      <span>{weight.whole}</span>
    </p>
  </div>
);
