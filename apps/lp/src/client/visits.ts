import { ANALYTICS_TOKEN, ORIGIN } from "../site";

/** Cloudflare Web Analytics で訪問を数える。手元や試しの公開では数えない。 */
export function countVisit() {
  if (location.origin !== ORIGIN) return;
  const script = document.createElement("script");
  script.type = "module";
  script.src = "https://static.cloudflareinsights.com/beacon.min.js";
  script.dataset.cfBeacon = JSON.stringify({ token: ANALYTICS_TOKEN });
  document.head.append(script);
}
