/** Addresses as the service worker sees them in `sender.url`. */

const LOOPBACK = /^(localhost|127(?:\.\d{1,3}){3}|\[::1\])$/i;

export interface PageAddress {
  /** Scheme, host, port and path. Query and fragment are dropped so tokens never reach the vault. */
  url: string;
  origin: string;
  host: string;
  https: boolean;
}

export function pageAddress(raw: unknown): PageAddress | null {
  if (typeof raw !== "string" || raw.length > 8192) return null;
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return null;
  }
  if (u.protocol !== "https:" && u.protocol !== "http:") return null;
  if (!u.hostname || u.username || u.password) return null;
  return { url: `${u.origin}${u.pathname}`, origin: u.origin, host: u.hostname.replace(/^www\./, ""), https: u.protocol === "https:" };
}

export const isLoopback = (host: string) => LOOPBACK.test(host);

const SECOND_LEVEL = new Set(["co", "com", "net", "org", "gov", "edu", "ac", "gob", "nic", "or", "ne", "go"]);

/**
 * A rough site key, only to decide where the save bar may show again after
 * a login redirects. Matching logins is the app's job, with the full Public
 * Suffix List.
 */
export function siteKey(host: string): string {
  const h = host.toLowerCase().replace(/\.$/, "");
  if (/^[\d.]+$/.test(h) || h.includes(":") || !h.includes(".")) return h;
  const labels = h.split(".");
  const take = labels.length >= 3 && labels.at(-1)!.length === 2 && SECOND_LEVEL.has(labels.at(-2)!) ? 3 : 2;
  return labels.slice(-take).join(".");
}

/** How long after a submit the save bar may follow a redirect to another host of the same site. */
export const FOLLOW_MS = 30_000;

/**
 * Where the save bar may show: the origin that took the password, or for a
 * short while another host of the same rough site, where a login redirects.
 * Hosting suffixes like github.io look like one site here, so not for long.
 */
export function barMayShow(capture: { origin: string; host: string; at: number }, top: { origin: string; host: string }, now: number): boolean {
  if (top.origin === capture.origin) return true;
  return now - capture.at < FOLLOW_MS && siteKey(top.host) === siteKey(capture.host);
}
