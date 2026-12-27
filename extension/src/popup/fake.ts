/**
 * A worker that answers from canned data, for the preview page and
 * screenshots. Built only with `build.mjs --preview`, never shipped.
 */
import type { ConnState, PopupStatus, SiteReply } from "../shared/messages";
import { WorkerError, type Replies, type SearchResult, type Worker } from "./worker";

const VAULT: SearchResult[] = [
  { id: "gh1", title: "GitHub", username: "jubarte", host: "github.com", otp: true },
  { id: "gh2", title: "GitHub", username: "jubarte-work@proton.me", host: "github.com", otp: false },
  { id: "nf", title: "Netflix", username: "me@mail.com", host: "netflix.com", otp: false },
  { id: "pm", title: "Proton Mail", username: "jubarte@proton.me", host: "proton.me", otp: true },
  { id: "nu", title: "Nubank", username: "123.456.789-00", host: "nubank.com.br", otp: false },
  { id: "st", title: "Steam", username: "jubarte_", host: "steampowered.com", otp: true },
  { id: "fg", title: "Figma", username: "me@mail.com", host: "figma.com", otp: false },
  { id: "gm", title: "Google", username: "jubarte@gmail.com", host: "google.com", otp: true },
];

export interface Scenario {
  state: ConnState;
  denied?: boolean;
  /** "github.com", "" for a tab without a page, "news.example" for a site without logins. */
  host: string;
}

export function scenario(name: string): Scenario {
  switch (name) {
    case "missing":
    case "offline":
    case "connecting":
    case "locked":
    case "unpaired":
      return { state: name, host: "github.com" };
    case "denied":
      return { state: "unpaired", denied: true, host: "github.com" };
    case "pairing":
      return { state: "pairing", host: "github.com" };
    case "empty":
      return { state: "ready", host: "news.ycombinator.com" };
    case "blank":
      return { state: "ready", host: "" };
    default:
      return { state: "ready", host: "github.com" };
  }
}

const words = ["Vapor", "lunar", "Tide", "ember", "Quiet", "orbit"];

export function fakeWorker(s: Scenario): Worker {
  let status: PopupStatus = { state: s.state, code: s.state === "pairing" ? "473 388" : null, denied: s.denied ?? false };
  const statusFns = new Set<(st: PopupStatus) => void>();
  const set = (next: PopupStatus) => {
    status = next;
    statusFns.forEach((f) => f(next));
  };
  let n = 0;
  const later = <T>(v: T, ms = 120) => new Promise<T>((r) => setTimeout(() => r(v), ms));

  const replies: { [K in keyof Replies]: (req: never) => Promise<Replies[K]> } = {
    site: () => {
      const items = VAULT.filter((x) => s.host && x.host === s.host).map(({ id, title, username, otp }) => ({ id, title, username, otp, exact: true }));
      const reply: SiteReply = { host: s.host, fields: s.host !== "", items };
      return later(reply);
    },
    fill: () => later({}),
    "fill-new": () => later({}),
    copy: () => later({ seconds: 30 }),
    search: (req: { q: string }) => {
      const q = req.q.trim().toLowerCase();
      const items = VAULT.filter((x) => !q || x.title.toLowerCase().includes(q) || x.host.includes(q) || x.username.toLowerCase().includes(q));
      return later({ items: q ? items : items.slice(0, 6) }, 60);
    },
    generate: (req: { length: number; symbols: boolean }) => {
      n += 1;
      const base = `${words[n % words.length]}7-Kq${req.symbols ? "#" : "x"}m2!Rv9.wQ4${req.symbols ? "&" : "p"}LtZ8c`;
      return later({ password: base.repeat(4).slice(0, req.length) }, 40);
    },
    pair: () => {
      set({ state: "pairing", code: null, denied: false });
      setTimeout(() => set({ state: "pairing", code: "473 388", denied: false }), 500);
      return later({});
    },
    "cancel-pair": () => {
      set({ state: "unpaired", code: null, denied: false });
      return later({});
    },
    unlock: () => later({}),
    lock: () => {
      set({ state: "locked", code: null, denied: false });
      return later({});
    },
    open: () => later({}),
    retry: () => later({}),
  };

  return {
    onStatus(f) {
      statusFns.add(f);
      f(status);
      return () => statusFns.delete(f);
    },
    onItems() {
      return () => undefined;
    },
    request(req) {
      if (status.state !== "ready" && !["pair", "cancel-pair", "unlock", "retry", "open"].includes(req.t)) {
        return Promise.reject(new WorkerError(status.state === "locked" ? "locked" : "offline"));
      }
      return (replies[req.t] as (r: typeof req) => Promise<never>)(req);
    },
    tabId: () => Promise.resolve(s.host ? 1 : null),
  };
}
