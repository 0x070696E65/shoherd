/** `<dialog>` の ref に渡す。表示している間、ほかの操作を受け付けないようにする。 */
export function showModal(dialog: HTMLDialogElement) {
  dialog.showModal();
  // 要素を消すだけでは、開く前にフォーカスがあった場所へ戻らない。
  return () => dialog.close();
}
