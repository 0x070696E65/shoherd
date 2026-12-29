import type { Copy } from "../copy";
import { MenuBarEnd } from "./icons";
import { Sheep } from "./Sheep";

/** 羊のほかは、アプリと同じ presets/icons.json の設計図を canvas に描く。並びは文言の順と同じ。 */
const DESIGNS = [null, "dog", "penguin", "rocket"];
const PACE = 0.75;

const Picture = ({ design }: { design: string | null }) =>
  design ? <canvas data-design={design} width={192} height={192} /> : <Sheep pace={PACE} />;

/** メニューバーのアイコンの見本。client/icons.ts が切り替える。 */
export const IconChoices = ({ choices }: { choices: Copy["icons"] }) => (
  <div className="demo icons">
    <div className="menu-bar">
      {DESIGNS.map((design, index) => (
        <span key={design} className="shown" hidden={index > 0}>
          <Picture design={design} />
        </span>
      ))}
      <MenuBarEnd />
    </div>
    <p className="prompt">{choices[0].prompt}</p>
    <div className="choices">
      {choices.map(({ name, prompt }, index) => (
        <button
          key={name}
          type="button"
          aria-pressed={index === 0}
          aria-label={name}
          data-prompt={prompt}
        >
          <Picture design={DESIGNS[index]} />
        </button>
      ))}
    </div>
  </div>
);
