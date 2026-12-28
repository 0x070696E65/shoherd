import { marked } from "marked";
import { COPY } from "../copy";
import { policyOf, type PolicyLocale } from "../locales";
import { Footer } from "../parts/Footer";
import { Header } from "../parts/Header";
import { Page } from "./Page";
import english from "./privacy.en.md?raw";
import japanese from "./privacy.ja.md?raw";

const DATE = "2026-12-28";
const VERSIONS = { en: policyOf("en"), ja: policyOf("ja") };
const TEXT = {
  en: {
    date: "Last updated December 28, 2026",
    description: "What the ShoHerd app and website read, store, and send.",
    body: english,
  },
  ja: {
    date: "最終更新日 2026年12月28日",
    description:
      "ShoHerd のアプリとウェブサイトが読み取るもの、保存するもの、外部に送るものの説明です。",
    body: japanese,
  },
};

export function Privacy({ locale }: { locale: PolicyLocale }) {
  const copy = COPY[locale];
  const title = copy.app["about.privacy"];
  const { date, description, body } = TEXT[locale];
  return (
    <Page
      locale={locale}
      title={`${title} | ShoHerd`}
      description={description}
      path={policyOf(locale)}
      versions={VERSIONS}
    >
      <Header locale={locale} copy={copy} versions={VERSIONS} />
      <main className="wrap policy">
        <h1>{title}</h1>
        <p className="date">
          <time dateTime={DATE}>{date}</time>
        </p>
        <div dangerouslySetInnerHTML={{ __html: marked.parse(body, { async: false }) }} />
      </main>
      <Footer locale={locale} copy={copy} />
    </Page>
  );
}
