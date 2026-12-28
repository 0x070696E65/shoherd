import type { Copy } from "../copy";
import { homeOf, LANGUAGES, LOCALES, type Locale } from "../locales";
import { LINKS } from "../site";
import { GitHub, Globe } from "./icons";
import { Sheep } from "./Sheep";

type Props = {
  locale: Locale;
  copy: Copy;
  /** ほかの言語の同じページ。なければ、言語の一覧を出さない */
  versions?: Partial<Record<Locale, string>>;
};

export function Header({ locale, copy, versions }: Props) {
  const home = homeOf(locale);
  return (
    <header className="site-header">
      <nav className="wrap">
        <a className="logo" href={home}>
          <Sheep />
          ShoHerd
        </a>
        <a className="section-link" href={`${home}#features`}>
          {copy.nav.features}
        </a>
        <a className="section-link" href={`${home}#tools`}>
          {copy.nav.tools}
        </a>
        <a
          className="icon-link"
          href={LINKS.repository}
          aria-label="GitHub"
          data-click="github-header"
        >
          <GitHub />
          <span>GitHub</span>
        </a>
        {versions && (
          <>
            <button
              type="button"
              className="icon-link"
              popoverTarget="languages"
              aria-label={`${copy.nav.language}: ${LANGUAGES[locale]}`}
            >
              <Globe />
              <span>{LANGUAGES[locale]}</span>
            </button>
            <ul id="languages" popover="auto">
              {LOCALES.map((other) => {
                const version = versions[other];
                return (
                  version && (
                    <li key={other}>
                      <a
                        href={version}
                        lang={other}
                        aria-current={other === locale ? "page" : undefined}
                      >
                        {LANGUAGES[other]}
                      </a>
                    </li>
                  )
                );
              })}
            </ul>
          </>
        )}
        <a className="button small" href={LINKS.download} data-click="download-header">
          {copy.download}
        </a>
      </nav>
    </header>
  );
}
