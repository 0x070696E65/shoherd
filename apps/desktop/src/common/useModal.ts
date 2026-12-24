import { useLayoutEffect, type RefObject } from "react";

/** 表示している間、ほかの操作を受け付けないようにする。 */
export function useModal(ref: RefObject<HTMLDialogElement | null>) {
  useLayoutEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    // 要素を消すだけでは、開く前にフォーカスがあった場所へ戻らない。
    return () => dialog?.close();
  }, [ref]);
}
