export const ORIGIN = "https://shoherd.pages.dev";

const REPOSITORY = "https://github.com/hukusuke1007/shoherd";
export const LINKS = {
  download: `${REPOSITORY}/releases/latest/download/ShoHerd.dmg`,
  repository: REPOSITORY,
  install: `${REPOSITORY}#install`,
  license: `${REPOSITORY}/blob/main/LICENSE`,
};

/** Cloudflare Web Analytics のサイトの番号。ページに載る公開の値で、秘密ではない。 */
export const ANALYTICS_TOKEN = "4ae09ff6405e4c7bb88e6487c4134506";

/** Google Search Console に、このサイトの持ち主だと示す値。消すと、検索の記録が見られなくなる。 */
export const SEARCH_CONSOLE = "pT6GBay4peD296ShJYbRck_1OChNamJKEOiuBIrFaGk";

/** 押された回数を数えるリンク。名前は、集計の表にそのまま残る。 */
export const CLICKS = [
  "download-header",
  "download-hero",
  "download-end",
  "github-header",
  "github-hero",
  "github-end",
  "github-footer",
  "linux",
] as const;
export type Click = (typeof CLICKS)[number];
