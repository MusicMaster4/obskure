/** Logins for a page, asked of the app with the address Chrome reports for the frame. */
import { client } from "./app";
import { setCount } from "./badge";
import type { MatchItem } from "./ops";
import { allTabs, type FrameInfo, type TabInfo } from "./tabs";

const FRESH_MS = 30_000;
const cache = new Map<string, { items: MatchItem[]; at: number }>();

export async function matches(url: string): Promise<MatchItem[]> {
  const hit = cache.get(url);
  if (hit && Date.now() - hit.at < FRESH_MS) return hit.items;
  const { items } = await client.request("match", { url });
  cache.set(url, { items, at: Date.now() });
  if (cache.size > 200) cache.delete(cache.keys().next().value!);
  return items;
}

export function forgetMatches(): void {
  cache.clear();
  for (const [, t] of allTabs()) t.matches = null;
}

/** Logins for a frame, last clicked first, and the badge for the top frame. */
export async function framesMatches(tabId: number, t: TabInfo, frame: FrameInfo): Promise<MatchItem[]> {
  const items = [...(await matches(frame.addr.url))];
  const last = t.lastFill;
  if (last && last.origin === frame.addr.origin && Date.now() - last.at < 10 * 60_000) {
    const i = items.findIndex((x) => x.id === last.id);
    if (i > 0) items.unshift(...items.splice(i, 1));
  }
  if (frame.frameId === 0) {
    t.matches = { url: frame.addr.url, items };
    setCount(tabId, items.length);
  }
  return items;
}

export function clearCounts(): void {
  for (const [tabId] of allTabs()) setCount(tabId, 0);
}
