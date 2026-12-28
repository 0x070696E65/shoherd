export const ORIGIN = "https://shoherd.pages.dev";

const REPOSITORY = "https://github.com/hukusuke1007/shoherd";
export const LINKS = {
  download: `${REPOSITORY}/releases/latest/download/ShoHerd.dmg`,
  repository: REPOSITORY,
  install: `${REPOSITORY}#install`,
  license: `${REPOSITORY}/blob/main/LICENSE`,
};

/** Cloudflare Web Analytics のサイトの番号。ページに載る公開の値で、秘密ではない。空なら計測しない。 */
export const ANALYTICS_TOKEN = "";

/** 押された回数を数えるリンク。名前は、集計の表にそのまま残る。 */
export const CLICKS = [
  "download-header",
  "download-hero",
  "download-end",
  "github-header",
  "github-hero",
  "github-footer",
  "linux",
] as const;
export type Click = (typeof CLICKS)[number];
