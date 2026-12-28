import type { AppText, Copy } from "../copy";
import { policyOf, type Locale } from "../locales";
import { LINKS } from "../site";

type Props = { locale: Locale; copy: Copy & { app: AppText } };

export const Footer = ({ locale, copy }: Props) => (
  <footer className="wrap site-footer">
    <p>{copy.unofficial}</p>
    <ul>
      <li>
        <a href={LINKS.repository} data-click="github-footer">
          GitHub
        </a>
      </li>
      <li>
        <a href={policyOf(locale)}>{copy.app["about.privacy"]}</a>
      </li>
      <li>
        <a href={LINKS.license}>MIT License</a>
      </li>
    </ul>
  </footer>
);
