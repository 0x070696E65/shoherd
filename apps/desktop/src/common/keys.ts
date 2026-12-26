import type { KeyboardEvent } from "react";

/** 日本語などの変換の確定でない Enter か。 */
export const isEnter = (event: KeyboardEvent) =>
  event.key === "Enter" &&
  !event.nativeEvent.isComposing &&
  // WebKit では、確定した Enter が変換の終わった後に届く。値だけが普通の 13 と違う。
  event.keyCode !== 229;
