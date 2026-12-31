// フォーカスの枠は、キーで操作しているときだけ出す。`:focus-visible` は、メニューから開いたときや、
// マウスで閉じて元のボタンに戻ったときに、WebKit の種類で答えが変わる。
const { dataset } = document.documentElement;
dataset.quiet = "";
addEventListener("keydown", () => delete dataset.quiet, true);
addEventListener("pointerdown", () => (dataset.quiet = ""), true);

/** `<dialog>` の ref に渡す。表示している間、ほかの操作を受け付けないようにする。 */
export function showModal(dialog: HTMLDialogElement) {
  dialog.showModal();
  // 要素を消すだけでは、開く前にフォーカスがあった場所へ戻らない。
  return () => dialog.close();
}
