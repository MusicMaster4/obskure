/** The popup talks over a port named "popup". Only our own popup page may open it. */
import { parsePopupRequest, type PopupPush, type PopupRequest, type PopupStatus, type SiteReply, type WorkerMessage } from "../shared/messages";
import { pageAddress } from "../shared/url";
import { client, demand } from "./app";
import type { ClientStatus } from "./client";
import { ClientError } from "./ops";
import { framesMatches } from "./sites";
import { loadTop } from "./store";
import { fillTarget, frameFor, peekTab, tab } from "./tabs";

const ports = new Set<chrome.runtime.Port>();

const POPUP_PAGE = () => chrome.runtime.getURL("popup.html");

function fromPopup(port: chrome.runtime.Port): boolean {
  const s = port.sender;
  if (port.name !== "popup" || !s || s.id !== chrome.runtime.id) return false;
  if (s.origin !== new URL(chrome.runtime.getURL("")).origin) return false;
  const url = s.url ?? "";
  return url === POPUP_PAGE() || url.startsWith(`${POPUP_PAGE()}?`) || url.startsWith(`${POPUP_PAGE()}#`);
}

const statusOf = (s: ClientStatus): PopupStatus => ({ state: s.state, code: s.code, denied: s.denied });

export function broadcast(push: PopupPush): void {
  for (const p of ports) {
    try {
      p.postMessage(push);
    } catch {
      ports.delete(p);
    }
  }
}

export function popupStatus(s: ClientStatus): void {
  broadcast({ t: "status", status: statusOf(s) });
}

export function onPopupConnect(port: chrome.runtime.Port): void {
  if (!fromPopup(port)) {
    port.disconnect();
    return;
  }
  ports.add(port);
  port.onDisconnect.addListener(() => ports.delete(port));
  port.onMessage.addListener((raw: unknown) => {
    const m = parsePopupRequest(raw);
    if (!m) return;
    handle(m)
      .then((r) => port.postMessage({ i: m.i, ok: true, ...r }))
      .catch((e: unknown) => port.postMessage({ i: m.i, ok: false, error: e instanceof ClientError ? e.code : "invalid" }));
  });
  port.postMessage({ t: "status", status: statusOf(client.current) } satisfies PopupPush);
  void demand(true);
}

/** The top frame of a tab, as its content script last reported it. Survives a worker restart. */
async function topFrame(tabId: number) {
  const t = tab(tabId);
  const known = t.frames.get(0);
  if (known) return known;
  const saved = await loadTop(tabId);
  const addr = saved && pageAddress(saved.url);
  if (!saved || !addr) return null;
  return frameFor(t, 0, saved.documentId, addr).frame;
}

async function handle(m: PopupRequest): Promise<object> {
  switch (m.t) {
    case "site": {
      const top = await topFrame(m.tabId);
      const t = peekTab(m.tabId);
      const reply: SiteReply = { host: top?.addr.host ?? "", fields: t ? fillTarget(t) !== null : false, items: [] };
      if (!top) return reply;
      const items = await framesMatches(m.tabId, tab(m.tabId), top);
      reply.items = items.map(({ id, title, username, otp, exact }) => ({ id, title, username, otp, exact }));
      return reply;
    }
    case "fill": {
      const target = fillTarget(tab(m.tabId));
      if (!target) throw new ClientError("not_found");
      const c = await client.request("fill", { id: m.id, url: target.addr.url });
      tab(m.tabId).lastFill = { id: m.id, username: c.username, origin: target.addr.origin, at: Date.now() };
      const msg: WorkerMessage = { t: "fill", auto: false, mode: "login", username: c.username, password: c.password };
      const r: unknown = await chrome.tabs.sendMessage(m.tabId, msg, { frameId: target.frameId, documentId: target.documentId });
      if (!(typeof r === "object" && r !== null && (r as { filled?: unknown }).filled === true)) throw new ClientError("not_found");
      return {};
    }
    case "fill-new": {
      const target = fillTarget(tab(m.tabId));
      if (!target) throw new ClientError("not_found");
      const msg: WorkerMessage = { t: "fill", auto: false, mode: "new", password: m.password };
      const r: unknown = await chrome.tabs.sendMessage(m.tabId, msg, { frameId: target.frameId, documentId: target.documentId });
      if (!(typeof r === "object" && r !== null && (r as { filled?: unknown }).filled === true)) throw new ClientError("not_found");
      return {};
    }
    case "copy":
      return client.request("copy", { id: m.id, field: m.field });
    case "search":
      return client.request("search", { q: m.q });
    case "generate":
      return client.request("generate", { length: m.length, symbols: m.symbols });
    case "pair":
      client.pair();
      return {};
    case "cancel-pair":
      client.cancelPair();
      return {};
    case "unlock":
      await demand(true);
      client.openApp();
      return {};
    case "lock":
      return client.request("lock", {});
    case "open":
      return client.request("open", m.id ? { id: m.id } : {});
    case "retry":
      await demand(true);
      return {};
  }
}
