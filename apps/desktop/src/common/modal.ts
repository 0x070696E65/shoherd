/** 最後の操作がキーか。`:focus-visible` は、メニューから開いたときに WebKit の種類で答えが変わる。 */
let isByKey = false;
addEventListener("keydown", () => (isByKey = true), true);
addEventListener("pointerdown", () => (isByKey = false), true);

/** `<dialog>` の ref に渡す。表示している間、ほかの操作を受け付けないようにする。 */
export function showModal(dialog: HTMLDialogElement) {
  // マウスで開いたときは、キーを押すまで、ボタンにフォーカスの枠を出さない。
  dialog.toggleAttribute("data-quiet", !isByKey);
  dialog.addEventListener("keydown", () => dialog.removeAttribute("data-quiet"), { once: true });
  dialog.showModal();
  // 要素を消すだけでは、開く前にフォーカスがあった場所へ戻らない。
  return () => dialog.close();
}
