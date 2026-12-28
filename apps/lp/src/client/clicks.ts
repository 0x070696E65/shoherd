/** 押されたリンクを数える。送るのは、リンクの名前とページの言語だけ。 */
export function countClicks() {
  const send = (event: MouseEvent) => {
    // 中央のボタンでは、新しいタブで開く。右のボタンは数えない。
    if (event.type === "auxclick" && event.button !== 1) return;
    const link = (event.target as Element).closest<HTMLElement>("[data-click]");
    if (!link) return;
    const click = { name: link.dataset.click, page: document.documentElement.lang };
    navigator.sendBeacon("/api/click", JSON.stringify(click));
  };
  addEventListener("click", send);
  addEventListener("auxclick", send);
}
