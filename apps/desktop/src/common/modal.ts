/** `<dialog>` の ref に渡す。表示している間、ほかの操作を受け付けないようにする。 */
export function showModal(dialog: HTMLDialogElement) {
  // マウスで開いたときは、キーを押すまで、ボタンにフォーカスの枠を出さない。
  dialog.toggleAttribute("data-quiet", !document.activeElement?.matches(":focus-visible"));
  dialog.addEventListener("keydown", () => dialog.removeAttribute("data-quiet"), { once: true });
  dialog.showModal();
  // 要素を消すだけでは、開く前にフォーカスがあった場所へ戻らない。
  return () => dialog.close();
}
