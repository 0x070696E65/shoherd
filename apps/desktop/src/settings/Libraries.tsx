import { useQuery } from "@tanstack/react-query";
import { ChevronDown } from "lucide-react";
import { useState } from "react";
import { useT } from "../common/i18n";

interface Library {
  name: string;
  version: string;
  license: string;
  url: string | null;
  /** `texts` の何番目か */
  texts: number[];
}

/** `pnpm --filter desktop libraries` で作る。大きいので、開いたときに初めて読む */
interface Licenses {
  libraries: Library[];
  texts: string[];
}

const read = async () => {
  const { default: json } = await import("./licenses.json?raw");
  return JSON.parse(json) as Licenses;
};

export function Libraries() {
  const t = useT();
  const [isOpen, setIsOpen] = useState(false);
  const { data } = useQuery({ queryKey: ["licenses"], queryFn: read, enabled: isOpen });
  return (
    <div className="libraries">
      <button
        type="button"
        className="link-row"
        aria-expanded={isOpen}
        onClick={() => setIsOpen(!isOpen)}
      >
        {t("about.libraries")}
        <span>{LIBRARY_COUNT}</span>
        <ChevronDown size={14} aria-hidden />
      </button>
      {isOpen && (
        <ul className="library-list" aria-label={t("about.libraries")}>
          {data?.libraries.map((library) => (
            <LibraryRow
              key={`${library.name} ${library.version}`}
              library={library}
              texts={data.texts}
            />
          ))}
        </ul>
      )}
    </div>
  );
}

function LibraryRow({ library, texts }: { library: Library; texts: string[] }) {
  const [isOpen, setIsOpen] = useState(false);
  const { name, version, license, url } = library;
  return (
    <li>
      <button
        type="button"
        className="link-row"
        aria-expanded={isOpen}
        onClick={() => setIsOpen(!isOpen)}
      >
        {name} <small>{version}</small>
        <span>{license}</span>
      </button>
      {isOpen && (
        <div className="library-text mono">
          {url}
          {library.texts.map((index) => (
            <pre key={index} className="mono">
              {texts[index]}
            </pre>
          ))}
        </div>
      )}
    </li>
  );
}
