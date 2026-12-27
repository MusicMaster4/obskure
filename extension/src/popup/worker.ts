/** How the popup talks to the service worker. The preview swaps in a fake with the same shape. */
import type { PopupPush, PopupRequest, PopupStatus, SiteReply } from "../shared/messages";

export interface SearchResult {
  id: string;
  title: string;
  username: string;
  host: string;
  otp: boolean;
}

export interface Replies {
  site: SiteReply;
  fill: object;
  "fill-new": object;
  copy: { seconds: number };
  search: { items: SearchResult[] };
  generate: { password: string };
  pair: object;
  "cancel-pair": object;
  unlock: object;
  lock: object;
  open: object;
  retry: object;
}

export class WorkerError extends Error {
  constructor(readonly code: string) {
    super(code);
  }
}

export interface Worker {
  /** Calls back with every status change, starting with the current one. */
  onStatus(f: (s: PopupStatus) => void): () => void;
  /** Items changed in the vault. */
  onItems(f: () => void): () => void;
  request<T extends PopupRequest["t"]>(req: Extract<PopupRequest, { t: T }>): Promise<Replies[T]>;
  /** The tab the popup acts on, or null when there is none. */
  tabId(): Promise<number | null>;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

export function connectWorker(): Worker {
  const port = chrome.runtime.connect({ name: "popup" });
  const statusFns = new Set<(s: PopupStatus) => void>();
  const itemFns = new Set<() => void>();
  const pending = new Map<number, { resolve: (v: never) => void; reject: (e: Error) => void }>();
  let last: PopupStatus | null = null;
  let next = 1;

  port.onMessage.addListener((m: unknown) => {
    if (!isObj(m)) return;
    if (typeof m.i === "number") {
      const p = pending.get(m.i);
      if (!p) return;
      pending.delete(m.i);
      if (m.ok === true) p.resolve(m as never);
      else p.reject(new WorkerError(typeof m.error === "string" ? m.error : "invalid"));
      return;
    }
    const push = m as PopupPush;
    if (push.t === "status") {
      last = push.status;
      statusFns.forEach((f) => f(push.status));
    } else if (push.t === "items") {
      itemFns.forEach((f) => f());
    }
  });
  port.onDisconnect.addListener(() => {
    for (const p of pending.values()) p.reject(new WorkerError("closed"));
    pending.clear();
  });

  return {
    onStatus(f) {
      statusFns.add(f);
      if (last) f(last);
      return () => statusFns.delete(f);
    },
    onItems(f) {
      itemFns.add(f);
      return () => itemFns.delete(f);
    },
    request(req) {
      const i = next++;
      return new Promise((resolve, reject) => {
        pending.set(i, { resolve: resolve as (v: never) => void, reject });
        port.postMessage({ ...req, i });
      });
    },
    async tabId() {
      const [active] = await chrome.tabs.query({ active: true, currentWindow: true });
      const self = await chrome.tabs.getCurrent();
      if (active && active.id !== undefined && active.id !== self?.id) return active.id;
      // Opened as a tab of its own: act on the tab used just before.
      const others = (await chrome.tabs.query({ currentWindow: true })).filter((t) => t.id !== self?.id && t.id !== undefined);
      others.sort((a, b) => (b.lastAccessed ?? 0) - (a.lastAccessed ?? 0));
      return others[0]?.id ?? null;
    },
  };
}
