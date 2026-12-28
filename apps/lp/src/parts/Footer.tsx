import type { Copy } from "../copy";
import { LINKS } from "../site";

export const Footer = ({ copy }: { copy: Copy }) => (
  <footer className="wrap site-footer">
    <p>{copy.unofficial}</p>
    <ul>
      <li>
        <a href={LINKS.repository} data-click="github-footer">
          GitHub
        </a>
      </li>
      <li>
        <a href={LINKS.license}>MIT License</a>
      </li>
    </ul>
  </footer>
);
