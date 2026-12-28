import type { ReactNode } from "react";
import { COPY } from "../copy";
import { homeOf, LOCALES, type Locale } from "../locales";
import { Connections } from "../parts/Connections";
import { ContextPile } from "../parts/ContextPile";
import { Files } from "../parts/Files";
import { Footer } from "../parts/Footer";
import { Header } from "../parts/Header";
import { IconChoices } from "../parts/IconChoices";
import { Apple, GitHub } from "../parts/icons";
import { Load } from "../parts/Load";
import { Phrases, Sentences } from "../parts/Phrases";
import { Running } from "../parts/Running";
import { Sheep } from "../parts/Sheep";
import { Sounds } from "../parts/Sounds";
import { ToolIcon, toolName, TOOLS } from "../parts/Tool";
import { LINKS, ORIGIN, type Click } from "../site";
import { Page } from "./Page";

const VERSIONS = Object.fromEntries(LOCALES.map((locale) => [locale, homeOf(locale)]));

/** デスクトップの上を歩く羊。速さと、動き始めの位置を変える */
const FLOCK = [
  { pace: 1.4, turn: 0.5 },
  { pace: 0.75, turn: 0.1 },
  { pace: 0.3, turn: 0.2 },
  { pace: 0.5, turn: 0.7 },
  { pace: 1, turn: 0.4 },
];

const Wall = ({ name }: { name: string }) => (
  <img className="wall" src={`/assets/walls/${name}.svg`} alt="" loading="lazy" />
);

/** アプリの画面。画像には、窓のまわりの影も入っている */
const Screen = ({ name, locale, alt = "" }: { name: string; locale: Locale; alt?: string }) => (
  <img
    className="screen"
    src={`/assets/screens/${name}.${locale}.webp`}
    width={2360}
    height={1660}
    alt={alt.replaceAll("|", "")}
    loading="lazy"
  />
);

const DownloadButton = ({ label, click }: { label: string; click: Click }) => (
  <a className="button" href={LINKS.download} data-click={click}>
    <Apple />
    {label}
  </a>
);

type FeatureProps = {
  title: string;
  body: string;
  id?: string;
  className?: string;
  children?: ReactNode;
};
const Feature = ({ title, body, id, className = "", children }: FeatureProps) => (
  <section className={`wrap feature ${className}`} id={id}>
    <h2>
      <Phrases>{title}</Phrases>
    </h2>
    <p>
      <Sentences>{body}</Sentences>
    </p>
    {children && <div className="scene">{children}</div>}
  </section>
);

export function Home({ locale }: { locale: Locale }) {
  const copy = COPY[locale];
  const { app, sections } = copy;
  return (
    <Page
      locale={locale}
      title={copy.title}
      description={copy.description}
      path={homeOf(locale)}
      versions={VERSIONS}
      about={{
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        name: "ShoHerd",
        description: copy.description,
        url: ORIGIN + homeOf(locale),
        inLanguage: locale,
        applicationCategory: "DeveloperApplication",
        operatingSystem: "macOS, Linux",
        offers: { "@type": "Offer", price: 0, priceCurrency: "USD" },
        downloadUrl: LINKS.download,
        license: LINKS.license,
        sameAs: LINKS.repository,
      }}
    >
      <Header locale={locale} copy={copy} versions={VERSIONS} />
      <main>
        <header className="wrap hero">
          <h1>
            {copy.h1.map((line) => (
              <span key={line}>{line}</span>
            ))}
          </h1>
          <p className="lead">
            <Sentences>{copy.lead}</Sentences>
          </p>
          <div className="actions">
            <DownloadButton label={copy.downloadForMac} click="download-hero" />
            <a className="button dark" href={LINKS.repository} data-click="github-hero">
              <GitHub />
              {copy.viewOnGitHub}
            </a>
          </div>
          <p className="note">
            {copy.note}{" "}
            <a href={LINKS.install} data-click="linux">
              {copy.linux}
            </a>
          </p>
          <div className="desktop">
            <div>
              <img className="wall" src="/assets/walls/hero.svg" alt="" />
              <div className="menu-bar">
                <Sheep pace={0.5} />
                <span>9:41</span>
              </div>
              <img
                className="screen"
                src={`/assets/screens/sessions.${locale}.webp`}
                width={2360}
                height={1660}
                alt={sections.running.title.replaceAll("|", "")}
                fetchPriority="high"
              />
            </div>
            {FLOCK.map(({ pace, turn }, index) => (
              <Sheep
                key={pace}
                className={`walker-${index + 1}`}
                pace={pace}
                turn={turn}
                isShaded
              />
            ))}
          </div>
        </header>

        <section className="wrap tools" id="tools" aria-label={copy.nav.tools}>
          <ul>
            {TOOLS.map((id) => (
              <li key={id}>
                <ToolIcon id={id} />
                {toolName(id)}
              </li>
            ))}
          </ul>
        </section>

        <Feature {...sections.running} id="features" className="on-running">
          <Wall name="running" />
          <Screen name="sessions" locale={locale} />
          <Running locale={locale} label={app["status.running"]} />
        </Feature>
        <Feature {...sections.context} className="on-context">
          <Wall name="context" />
          <div className="pile">
            <Sheep nod={20} isShaded />
            <ContextPile app={app} />
          </div>
          <Screen name="context" locale={locale} alt={sections.context.title} />
        </Feature>
        <Feature {...sections.network} className="on-network">
          <Wall name="network" />
          <Sheep isShaded />
          <Connections />
        </Feature>
        <Feature {...sections.load} className="on-load">
          <Wall name="load" />
          <Load locale={locale} app={app} stages={copy.stages} />
        </Feature>
        <Feature {...sections.files} className="on-files">
          <Wall name="files" />
          <Sheep nod={6} isShaded />
          <Files locale={locale} app={app} heading={copy.folders} />
        </Feature>

        <div className="wrap pair">
          <section>
            <Sounds locale={locale} app={app} prompts={copy.sounds} />
            <h2>
              <Phrases>{sections.sound.title}</Phrases>
            </h2>
            <p>{sections.sound.body}</p>
          </section>
          <section>
            <IconChoices choices={copy.icons} />
            <h2>
              <Phrases>{sections.icons.title}</Phrases>
            </h2>
            <p>{sections.icons.body}</p>
          </section>
        </div>

        <Feature {...sections.privacy} />

        <section className="end">
          <Wall name="end" />
          <h2>
            {copy.end.map((line) => (
              <span key={line}>{line}</span>
            ))}
          </h2>
          <DownloadButton label={copy.downloadForMac} click="download-end" />
          <Sheep pace={0.5} isShaded />
        </section>
      </main>
      <Footer locale={locale} copy={copy} />
    </Page>
  );
}
