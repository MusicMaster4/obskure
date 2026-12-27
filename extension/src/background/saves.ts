/**
 * Offer to save or update after a submit that looks successful. The typed
 * password is held here, in memory, for at most two minutes and never written
 * to storage. The bar is shown again on the page a login redirects to.
 */
import type { FormKind, WorkerMessage } from "../shared/messages";
import { barMayShow, type PageAddress } from "../shared/url";
import { client } from "./app";
import { ClientError } from "./ops";
import { peekTab, tab, type Capture, type FrameInfo } from "./tabs";

const KEEP_MS = 120_000;
const USERNAME_MS = 300_000;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

function forget(tabId: number) {
  const t = peekTab(tabId);
  if (t?.capture) {
    t.capture.password = "";
    t.capture = null;
  }
  clearTimeout(timers.get(tabId));
  timers.delete(tabId);
}

export function rememberUsername(tabId: number, addr: PageAddress, value: string): void {
  tab(tabId).username = { value, origin: addr.origin, at: Date.now() };
}

export function captured(tabId: number, frame: FrameInfo, kind: FormKind, username: string, password: string): void {
  const t = tab(tabId);
  forget(tabId);
  let name = username;
  if (!name && t.username && t.username.origin === frame.addr.origin && Date.now() - t.username.at < USERNAME_MS) name = t.username.value;
  if (!name && t.lastFill && t.lastFill.origin === frame.addr.origin) name = t.lastFill.username;
  t.capture = { kind, username: name, password, addr: frame.addr, documentId: frame.documentId, at: Date.now(), check: null };
  timers.set(
    tabId,
    setTimeout(() => forget(tabId), KEEP_MS),
  );
}

/** The capturing page saw its form go away without a reload. */
export function succeeded(tabId: number, documentId: string): void {
  const c = peekTab(tabId)?.capture;
  if (c && !c.check && c.documentId === documentId) void evaluate(tabId, c);
}

/** A new top document after a capture: either the redirect after a login, or the same form again. */
export function topLoaded(tabId: number, top: FrameInfo): void {
  const c = peekTab(tabId)?.capture;
  if (!c || c.documentId === top.documentId) return;
  if (c.check) {
    showBar(tabId, c);
    return;
  }
  if (top.loginShown && top.addr.origin === c.addr.origin) return;
  void evaluate(tabId, c);
}

async function evaluate(tabId: number, c: Capture) {
  try {
    const r = await client.request("check", { url: c.addr.url, username: c.username, password: c.password });
    if (peekTab(tabId)?.capture !== c) return;
    if (r.action === "none") {
      forget(tabId);
      return;
    }
    c.check = { action: r.action, title: r.title, ...(r.id ? { id: r.id } : {}) };
    showBar(tabId, c);
  } catch {
    forget(tabId);
  }
}

function showBar(tabId: number, c: Capture) {
  const top = peekTab(tabId)?.frames.get(0);
  if (!top || !c.check || !barMayShow({ ...c.addr, at: c.at }, top.addr, Date.now())) return;
  const msg: WorkerMessage = { t: "bar", action: c.check.action, host: c.addr.host, username: c.username, title: c.check.title };
  chrome.tabs.sendMessage(tabId, msg, { frameId: 0, documentId: top.documentId }).catch(() => undefined);
}

export async function answer(tabId: number, choice: "save" | "dismiss"): Promise<{ ok: boolean; error?: string }> {
  const c = peekTab(tabId)?.capture;
  if (!c?.check) return { ok: false, error: "invalid" };
  if (choice === "dismiss") {
    forget(tabId);
    return { ok: true };
  }
  const title = c.check.title || c.addr.host;
  try {
    await client.request("save", {
      url: c.addr.url,
      title,
      username: c.username,
      password: c.password,
      ...(c.check.action === "update" && c.check.id ? { id: c.check.id } : {}),
    });
    forget(tabId);
    return { ok: true };
  } catch (e) {
    return { ok: false, error: e instanceof ClientError ? e.code : "invalid" };
  }
}

export function closeBars(tabId: number): void {
  const top = peekTab(tabId)?.frames.get(0);
  if (!top) return;
  const msg: WorkerMessage = { t: "bar-close" };
  chrome.tabs.sendMessage(tabId, msg, { frameId: 0, documentId: top.documentId }).catch(() => undefined);
}

export function tabClosed(tabId: number): void {
  forget(tabId);
}
