import { COPY } from "../copy";
import { homeOf } from "../locales";
import { Header } from "../parts/Header";
import { Sheep } from "../parts/Sheep";
import { Page } from "./Page";

const TEXT = {
  en: { title: "This page doesn’t exist", home: "Go to the home page" },
  ja: { title: "ページが見つかりません", home: "トップページへ" },
};

export function NotFound({ locale }: { locale: keyof typeof TEXT }) {
  const { title, home } = TEXT[locale];
  return (
    <Page locale={locale} title={`${title} | ShoHerd`} description={title}>
      <Header locale={locale} copy={COPY[locale]} />
      <main className="wrap missing">
        <Sheep pace={0.5} isShaded />
        <h1>{title}</h1>
        <a className="button" href={homeOf(locale)}>
          {home}
        </a>
      </main>
    </Page>
  );
}
