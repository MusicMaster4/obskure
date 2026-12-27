/**
 * chrome.storage holds the pairing key and nothing else secret. The rest is
 * bookkeeping that lets a restarted worker carry on.
 */
import { fromBase64, toBase64 } from "../shared/bytes";
import { isId, isInt, isObj, isStr } from "../shared/check";
import type { Pairing, PairingStore } from "./client";
import type { RetryState } from "./reconnect";

const PAIRING = "pairing";
const RELOADED = "reloadedFor";
const RETRY = "retry";

export const pairingStore: PairingStore = {
  async load() {
    const v = (await chrome.storage.local.get(PAIRING))[PAIRING];
    if (!isObj(v) || !isId(v.id) || !isStr(v.key, 64, 40)) return null;
    try {
      const key = fromBase64(v.key);
      return key.length === 32 ? { id: v.id, key } : null;
    } catch {
      return null;
    }
  },
  async save(p: Pairing) {
    await chrome.storage.local.set({ [PAIRING]: { id: p.id, key: toBase64(p.key) } });
  },
  async clear() {
    await chrome.storage.local.remove(PAIRING);
  },
};

/** Keeps content scripts away from storage, so a compromised renderer cannot read the pairing key. */
export async function restrictStorage(): Promise<void> {
  for (const area of [chrome.storage.local, chrome.storage.session]) {
    try {
      await area.setAccessLevel({ accessLevel: "TRUSTED_CONTEXTS" });
    } catch {
      // Older Chrome only supports it on session storage; local is still extension-only by default there.
    }
  }
}

export async function reloadedFor(): Promise<string | null> {
  const v = (await chrome.storage.local.get(RELOADED))[RELOADED];
  return typeof v === "string" ? v : null;
}

export async function setReloadedFor(version: string): Promise<void> {
  await chrome.storage.local.set({ [RELOADED]: version });
}

export async function loadRetry(): Promise<RetryState | null> {
  const v = (await chrome.storage.session.get(RETRY))[RETRY];
  if (!isObj(v) || !isInt(v.attempt, 0, 1000) || !isInt(v.retryAt, 0, Number.MAX_SAFE_INTEGER) || typeof v.auto !== "boolean") return null;
  return { attempt: v.attempt, retryAt: v.retryAt, auto: v.auto, ...(v.quit === true ? { quit: true } : {}) };
}

export function saveRetry(s: RetryState): void {
  chrome.storage.session.set({ [RETRY]: s }).catch(() => undefined);
}

const SIGNUP = "signup";
const SITES_MAX = 500;

/** The default email bar per site. Session storage: forgotten when the browser restarts. */
export interface SignupState {
  /** Sites where the owner closed it. */
  closed: string[];
  /** When it was last shown, per site. */
  shown: Record<string, number[]>;
}

export async function loadSignupState(): Promise<SignupState> {
  const v: unknown = (await chrome.storage.session.get(SIGNUP).catch(() => ({}) as Record<string, unknown>))[SIGNUP];
  const out: SignupState = { closed: [], shown: {} };
  if (!isObj(v)) return out;
  if (Array.isArray(v.closed)) out.closed = v.closed.filter((x): x is string => isStr(x, 253, 1)).slice(-SITES_MAX);
  if (isObj(v.shown)) {
    for (const [site, times] of Object.entries(v.shown).slice(-SITES_MAX)) {
      if (isStr(site, 253, 1) && Array.isArray(times)) out.shown[site] = times.filter((x): x is number => isInt(x, 0, Number.MAX_SAFE_INTEGER)).slice(-10);
    }
  }
  return out;
}

export function saveSignupState(s: SignupState): void {
  const sites = Object.keys(s.shown);
  for (const site of sites.slice(0, Math.max(0, sites.length - SITES_MAX))) delete s.shown[site];
  s.closed = s.closed.slice(-SITES_MAX);
  chrome.storage.session.set({ [SIGNUP]: s }).catch(() => undefined);
}

export interface TopFrame {
  url: string;
  documentId: string;
}

const topKey = (tabId: number) => `top:${tabId}`;

export function saveTop(tabId: number, top: TopFrame): void {
  chrome.storage.session.set({ [topKey(tabId)]: top }).catch(() => undefined);
}

export async function loadTop(tabId: number): Promise<TopFrame | null> {
  const v = (await chrome.storage.session.get(topKey(tabId)))[topKey(tabId)];
  if (!isObj(v) || !isStr(v.url, 8192, 1) || !isStr(v.documentId, 128, 1)) return null;
  return { url: v.url, documentId: v.documentId };
}

export function forgetTop(tabId: number): void {
  chrome.storage.session.remove(topKey(tabId)).catch(() => undefined);
}
