/**
 * Requests from content scripts. Each one acts for the frame Chrome says sent
 * it: the address is `sender.url`, never anything the page could write.
 */
import type { ContentMessage, FillReply, MenuReply, WorkerMessage } from "../shared/messages";
import { pageAddress } from "../shared/url";
import { client, demand } from "./app";
import { ClientError } from "./ops";
import { answer, captured, rememberUsername, succeeded, topLoaded } from "./saves";
import { framesMatches } from "./sites";
import { saveTop } from "./store";
import { frameFor, tab, type FrameInfo } from "./tabs";

export interface ContentSender {
  tabId: number;
  frameId: number;
  documentId: string;
  url: string;
}

/** Only our own content scripts, in a web page with a real tab. */
export function contentSender(s: chrome.runtime.MessageSender): ContentSender | null {
  if (s.id !== chrome.runtime.id) return null;
  if (!s.tab || typeof s.tab.id !== "number" || s.tab.id < 0) return null;
  if (typeof s.frameId !== "number" || s.frameId < 0) return null;
  if (typeof s.documentId !== "string" || !s.documentId) return null;
  if (typeof s.url !== "string" || !pageAddress(s.url)) return null;
  return { tabId: s.tab.id, frameId: s.frameId, documentId: s.documentId, url: s.url };
}

const AUTOFILL_MAX = 3;

const errorOf = (e: unknown) => (e instanceof ClientError ? e.code : "invalid");

export async function handleContent(m: ContentMessage, s: ContentSender): Promise<unknown> {
  const addr = pageAddress(s.url)!;
  const t = tab(s.tabId);
  const { frame, fresh } = frameFor(t, s.frameId, s.documentId, addr);
  if (s.frameId === 0) saveTop(s.tabId, { url: addr.url, documentId: s.documentId });

  switch (m.t) {
    case "frame": {
      frame.fields = m.fields;
      frame.visible = m.visible;
      frame.loginShown = m.loginShown;
      if (s.frameId === 0 && fresh) topLoaded(s.tabId, frame);
      if (m.fields) {
        await demand(false);
        await refresh(s.tabId, frame);
      }
      return { state: client.current.state };
    }
    case "focus":
      t.focus = s.frameId;
      return {};
    case "menu": {
      await demand(false);
      const reply: MenuReply = { state: client.current.state, host: addr.host, items: [] };
      if (client.current.state !== "ready" || m.kind === "new") return reply;
      try {
        let items = await framesMatches(s.tabId, t, frame);
        if (m.kind === "otp") items = items.filter((x) => x.otp);
        for (const x of items) frame.offered.add(x.id);
        reply.items = items.map(({ id, title, username, otp }) => ({ id, title, username, otp }));
      } catch (e) {
        reply.state = errorOf(e) === "locked" ? "locked" : client.current.state;
      }
      return reply;
    }
    case "fill": {
      if (!frame.offered.has(m.id)) return { error: "invalid" } satisfies FillReply;
      try {
        const c = await client.request("fill", { id: m.id, url: addr.url });
        t.lastFill = { id: m.id, username: c.username, origin: addr.origin, at: Date.now() };
        const reply: FillReply = {};
        if (m.part !== "password") reply.username = c.username;
        if (m.part !== "username") reply.password = c.password;
        return reply;
      } catch (e) {
        return { error: errorOf(e) } satisfies FillReply;
      }
    }
    case "otp": {
      if (!frame.offered.has(m.id)) return { error: "invalid" };
      try {
        const r = await client.request("otp", { id: m.id, url: addr.url });
        return { code: r.code };
      } catch (e) {
        return { error: errorOf(e) };
      }
    }
    case "generate":
      try {
        return { password: (await client.request("generate", {})).password };
      } catch (e) {
        return { error: errorOf(e) };
      }
    case "captured":
      captured(s.tabId, frame, m.kind, m.username, m.password);
      return {};
    case "username":
      rememberUsername(s.tabId, addr, m.username);
      return {};
    case "success":
      succeeded(s.tabId, s.documentId);
      return {};
    case "bar":
      return answer(s.tabId, m.choice);
    case "open":
      await demand(true);
      client.openApp();
      return {};
  }
}

/** Badge count, and a fill on page load when every rule in docs/PROTOCOL.md holds. */
export async function refresh(tabId: number, frame: FrameInfo): Promise<void> {
  if (client.current.state !== "ready") return;
  const t = tab(tabId);
  let items;
  try {
    items = await framesMatches(tabId, t, frame);
  } catch {
    return;
  }
  const only = items.length === 1 ? items[0]! : null;
  const rules =
    only !== null &&
    only.exact &&
    frame.frameId === 0 &&
    frame.addr.https &&
    frame.visible &&
    client.current.autofill &&
    frame.autofills < AUTOFILL_MAX;
  if (!rules) return;
  frame.autofills += 1;
  try {
    const c = await client.request("fill", { id: only.id, url: frame.addr.url });
    const msg: WorkerMessage = { t: "fill", auto: true, mode: "login", username: c.username, password: c.password };
    await chrome.tabs.sendMessage(tabId, msg, { frameId: 0, documentId: frame.documentId });
  } catch {
    // The page moved on or the app said no: nothing to fill.
  }
}
