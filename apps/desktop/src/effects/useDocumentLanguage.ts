import { useEffect } from "react";

/** 画面の言語を `<html lang>` に伝える。React が描く範囲の外にある。 */
export function useDocumentLanguage(language: string) {
  useEffect(() => {
    document.documentElement.lang = language;
  }, [language]);
}
