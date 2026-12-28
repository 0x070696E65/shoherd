type Parent = Document | Element;

export function one(selector: string, parent: Parent = document) {
  const found = parent.querySelector<HTMLElement>(selector);
  if (!found) throw new Error(`${selector} がない`);
  return found;
}

export const all = <T extends Element = HTMLElement>(
  selector: string,
  parent: Parent = document,
) => [...parent.querySelectorAll<T>(selector)];

/** 動きを減らす設定なら、見本は自分で操作したときだけ変わる。 */
export const isStill = matchMedia("(prefers-reduced-motion: reduce)").matches;

/** `element` が見えているかどうかを答える関数を返す。見えない所の絵は動かさない。 */
export function watchVisible(element: Element, threshold = 0) {
  let isVisible = false;
  const observer = new IntersectionObserver(
    (entries) => {
      isVisible = entries.at(-1)?.isIntersecting ?? false;
    },
    { threshold },
  );
  observer.observe(element);
  return () => isVisible;
}

/** 見える所に来たとみなす割合 */
const ENOUGH = 0.6;

/**
 * `element` の大部分が見えたら `start` を、まったく見えなくなったら `rewind` を呼ぶ。
 * 返す関数を呼ぶと、それからはどちらも呼ばない。
 */
export function playInView(element: Element, start: () => void, rewind: () => void) {
  let isPlaying = false;
  const observer = new IntersectionObserver(
    (entries) => {
      const entry = entries.at(-1);
      if (!entry) return;
      const { intersectionRatio, intersectionRect, isIntersecting, rootBounds } = entry;
      // 画面より大きい見本は、画面をどれだけ占めているかで決める。
      const share = intersectionRect.height / (rootBounds?.height ?? innerHeight);
      if (!isPlaying && Math.max(intersectionRatio, share) >= ENOUGH) {
        isPlaying = true;
        start();
      } else if (isPlaying && !isIntersecting) {
        isPlaying = false;
        rewind();
      }
    },
    { threshold: Array.from({ length: 21 }, (_, index) => index / 20) },
  );
  observer.observe(element);
  return () => observer.disconnect();
}

/** 何番目のボタンが押されたかを `run` に渡す。 */
export function onPress(buttons: Element[], run: (index: number) => void) {
  for (const [index, button] of buttons.entries()) {
    button.addEventListener("click", () => run(index));
  }
}

/** `buttons` のうち `index` 番目だけを、押した状態にする。 */
export function press(buttons: Element[], index: number) {
  for (const [at, button] of buttons.entries()) {
    button.setAttribute("aria-pressed", String(at === index));
  }
}
