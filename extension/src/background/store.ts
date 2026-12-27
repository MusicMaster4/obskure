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
  return { attempt: v.attempt, retryAt: v.retryAt, auto: v.auto };
}

export function saveRetry(s: RetryState): void {
  chrome.storage.session.set({ [RETRY]: s }).catch(() => undefined);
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
