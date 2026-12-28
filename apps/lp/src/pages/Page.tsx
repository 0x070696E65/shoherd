import type { ReactNode } from "react";
import { LOCALES, type Locale } from "../locales";
import { ORIGIN, SEARCH_CONSOLE } from "../site";

type Props = {
  locale: Locale;
  title: string;
  description: string;
  /** このページの場所。検索に出さないページにはない */
  path?: string;
  /** 同じ内容の、ほかの言語のページ */
  versions?: Partial<Record<Locale, string>>;
  /** 検索や AI に伝える、ページの中身。schema.org の形で書く */
  about?: object;
  children: ReactNode;
};

/** すべてのページに共通の外側。 */
export function Page({ locale, title, description, path, versions, about, children }: Props) {
  const image = `${ORIGIN}/og/${locale}.jpg`;
  return (
    <html lang={locale}>
      <head>
        <meta charSet="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <title>{title}</title>
        <meta name="description" content={description} />
        <meta name="google-site-verification" content={SEARCH_CONSOLE} />
        <link rel="icon" href="/assets/logos/shoherd-icon.svg" type="image/svg+xml" />
        <link rel="apple-touch-icon" href="/assets/logos/shoherd-icon.png" />
        {locale === "ja" &&
          ["400", "800"].map((weight) => (
            <link
              key={weight}
              rel="preload"
              as="font"
              type="font/woff2"
              href={`/assets/fonts/ja-${weight}.woff2`}
              crossOrigin=""
            />
          ))}
        {path === undefined ? (
          <meta name="robots" content="noindex" />
        ) : (
          <>
            <link rel="canonical" href={ORIGIN + path} />
            {LOCALES.map((other) => {
              const version = versions?.[other];
              return (
                version && (
                  <link key={other} rel="alternate" hrefLang={other} href={ORIGIN + version} />
                )
              );
            })}
            <link rel="alternate" hrefLang="x-default" href={ORIGIN + (versions?.en ?? path)} />
            <meta property="og:type" content="website" />
            <meta property="og:site_name" content="ShoHerd" />
            <meta property="og:title" content={title} />
            <meta property="og:description" content={description} />
            <meta property="og:url" content={ORIGIN + path} />
            <meta property="og:image" content={image} />
            <meta property="og:image:width" content="1200" />
            <meta property="og:image:height" content="630" />
            <meta name="twitter:card" content="summary_large_image" />
          </>
        )}
        {about && (
          <script
            type="application/ld+json"
            dangerouslySetInnerHTML={{ __html: JSON.stringify(about) }}
          />
        )}
      </head>
      <body>{children}</body>
    </html>
  );
}
