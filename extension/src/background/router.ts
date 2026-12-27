/**
 * Requests from content scripts. Each one acts for the frame Chrome says sent
 * it: the address is `sender.url`, never anything the page could write.
 */
import { isObj } from "../shared/check";
import { isRatio, type ContentMessage, type FillReply, type MenuReply, type WorkerMessage } from "../shared/messages";
import { pageAddress } from "../shared/url";
import { client, demand } from "./app";
import { generateFor } from "./generate";
import { ClientError } from "./ops";
import { answer, captured, failed, recentUsername, rememberUsername, succeeded, topLoaded } from "./saves";
import { addresses, closeSignup, signupBar } from "./signup";
import { framesMatches } from "./sites";
import { saveTop } from "./store";
import type { ContentSender } from "./sender";
import { frameFor, tab, type FrameInfo } from "./tabs";

/**
 * A parent page can zoom a frame with CSS until our menu in it is a few
 * pixels wide, which no check inside the frame can see. The frame then has
 * another devicePixelRatio than the top. Unknown counts as zoomed.
 */
async function zoomedFrame(tabId: number, frameId: number, dpr: number): Promise<boolean> {
  if (frameId === 0) return false;
  try {
    const ask: WorkerMessage = { t: "zoom" };
    const r: unknown = await chrome.tabs.sendMessage(tabId, ask, { frameId: 0 });
    const top = isObj(r) && isRatio(r.dpr) ? r.dpr : null;
    return top === null || Math.abs(dpr / top - 1) > 0.01;
  } catch {
    return true;
  }
}

const AUTOFILL_MAX = 3;
/** The host tries 10 seconds to reach an app it starts. */
const START_MS = 12_000;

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
      frame.forms = m.forms;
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
      await demand(m.click);
      // A click may have just started the app: answer once it says where it stands.
      if (m.click) await client.settled(START_MS);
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
      if (await zoomedFrame(s.tabId, s.frameId, m.dpr)) return { error: "invalid" } satisfies FillReply;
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
      if (await zoomedFrame(s.tabId, s.frameId, m.dpr)) return { error: "invalid" };
      try {
        const r = await client.request("otp", { id: m.id, url: addr.url });
        return { code: r.code };
      } catch (e) {
        return { error: errorOf(e) };
      }
    }
    case "generate":
      try {
        return { password: await generateFor(addr.url, m.length, m.symbols) };
      } catch (e) {
        return { error: errorOf(e) };
      }
    case "captured":
      captured(s.tabId, frame, m.kind, m.username, m.password, m.sure);
      return {};
    case "username":
      rememberUsername(s.tabId, addr, m.username);
      return {};
    case "success":
      succeeded(s.tabId, s.documentId);
      return {};
    case "failed":
      failed(s.tabId, s.documentId);
      return {};
    case "bar":
      return answer(s.tabId, m.choice);
    case "signup":
      return signupBar(frame);
    case "signup-close":
      await closeSignup(frame);
      return {};
    case "emails":
      return { addresses: await addresses(frame, m.login) };
    case "flow":
      return { address: recentUsername(s.tabId, addr) };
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
