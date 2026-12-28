import { size } from "../shared/format";
import { all, isStill, one, onPress, playInView } from "./dom";

const FOLDER = `<svg viewBox="0 0 120 92"><path d="M6 14a8 8 0 0 1 8-8h28l12 12h52a8 8 0 0 1 8 8v52a8 8 0 0 1-8 8H14a8 8 0 0 1-8-8z" fill="#4a8de0"/><path d="M6 32h108v46a8 8 0 0 1-8 8H14a8 8 0 0 1-8-8z" fill="#7db8ff"/></svg>`;
/** 消して見せる数と、始めるまでの時間、間隔 */
const SHOWN = 3;
const FIRST = 800;
const INTERVAL = 2000;

/** フォルダが `from` から飛んで、羊の口に入る。途中でスクロールしても口に向かうように、ページの上の位置で動かす。 */
function fly(from: Element, sheep: Element) {
  const [start, mouth] = [from, sheep].map((element) => element.getBoundingClientRect());
  const folder = document.createElement("div");
  folder.className = "flying-folder";
  folder.innerHTML = FOLDER;
  document.body.append(folder);
  const at = (x: number, y: number) => `translate(${x + scrollX - 27}px, ${y + scrollY - 21}px)`;
  const [x1, y1] = [start.x + start.width / 2, start.y + start.height / 2];
  const [x2, y2] = [mouth.x + mouth.width * 0.94, mouth.y + mouth.height * 0.55];
  const top = at((x1 + x2) / 2, Math.min(y1, y2) - 60);
  const flight = folder.animate(
    [
      { transform: `${at(x1, y1)} scale(0.5)`, opacity: 0 },
      { transform: `${at(x1, y1)} scale(1)`, opacity: 1, offset: 0.15 },
      { transform: `${top} scale(1.15) rotate(-12deg)`, offset: 0.55 },
      { transform: `${at(x2, y2)} scale(0.2) rotate(-40deg)`, opacity: 1 },
    ],
    { duration: 750, easing: "ease-in-out" },
  );
  flight.onfinish = () => {
    folder.remove();
    sheep.animate([{ scale: "1" }, { scale: "1.05 0.95" }, { scale: "1" }], { duration: 220 });
  };
}

/** 作ったフォルダを消す見本。見える所に来てから、消すボタンを押すまでは、上から順に消して見せる。 */
export function runFiles() {
  const scene = one(".on-files .scene");
  const sheep: Element = one(".sheep", scene);
  const moved = one(".moved", scene);
  const total = one(".total", scene);
  // 狭い画面では、下の行を隠している。
  const rows = all(".files li", scene).filter((row) => getComputedStyle(row).display !== "none");
  const buttonOf = (row: Element) => one("button", row);
  const left = () => rows.filter((row) => !row.classList.contains("is-gone"));
  const unit = document.documentElement.lang === "ja" ? " 件" : "";
  const count = () => {
    const rest = left();
    const megabytes = rest.reduce((sum, row) => sum + Number(row.dataset.megabytes), 0);
    total.textContent = `${rest.length}${unit}\u2003${size(megabytes)}`;
  };
  const reset = () => {
    for (const row of rows) row.classList.remove("is-gone");
    count();
  };
  let hiding: ReturnType<typeof setTimeout> | undefined;
  const remove = (row: Element) => {
    if (row.classList.contains("is-gone")) return;
    if (!isStill) fly(buttonOf(row), sheep);
    row.classList.add("is-gone");
    count();
    moved.classList.add("is-shown");
    clearTimeout(hiding);
    hiding = setTimeout(() => moved.classList.remove("is-shown"), 1500);
    if (left().length === 0) setTimeout(reset, 2200);
  };
  count();

  const buttons = rows.map(buttonOf);
  if (isStill) {
    onPress(buttons, (index) => remove(rows[index]));
    return;
  }
  let timer: ReturnType<typeof setTimeout> | undefined;
  const removeNext = () => {
    timer = setTimeout(removeNext, INTERVAL);
    const next = left()[0];
    if (rows.length - left().length >= SHOWN) {
      reset();
      return;
    }
    const button = buttonOf(next);
    button.classList.add("is-hit");
    setTimeout(() => {
      button.classList.remove("is-hit");
      remove(next);
    }, 350);
  };
  const cancel = playInView(
    scene,
    () => {
      timer = setTimeout(removeNext, FIRST);
    },
    () => {
      clearTimeout(timer);
      reset();
    },
  );
  onPress(buttons, (index) => {
    cancel();
    clearTimeout(timer);
    remove(rows[index]);
  });
}
