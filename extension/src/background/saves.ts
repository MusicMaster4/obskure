/**
 * After a submit that looks successful, ask the app what to do and follow
 * its answer: save at once and say "Saved" with "Undo", or ask. The typed
 * password is held here, in memory, for at most two minutes and never written
 * to storage. The bar is shown again on the page a login redirects to.
 */
import type { BarChoice, FormKind, WorkerMessage } from "../shared/messages";
import { barMayShow, type PageAddress } from "../shared/url";
import { client } from "./app";
import { ClientError } from "./ops";
import { peekTab, tab, type Capture, type FrameInfo } from "./tabs";

const KEEP_MS = 120_000;
const USERNAME_MS = 300_000;
/** A page that just loaded may still be drawing its form: wait before calling the submit a success. */
export const SETTLE_MS = 1500;
/** How long "Saved" stays. */
export const SAVED_MS = 8000;
/** How long the app takes an automatic save back. */
const UNDO_MS = 120_000;
const timers = new Map<number, ReturnType<typeof setTimeout>>();
const settling = new Map<number, ReturnType<typeof setTimeout>>();

function forget(tabId: number) {
  const t = peekTab(tabId);
  if (t?.capture) {
    t.capture.password = "";
    t.capture = null;
  }
  clearTimeout(timers.get(tabId));
  timers.delete(tabId);
  clearTimeout(settling.get(tabId));
  settling.delete(tabId);
}

export function rememberUsername(tabId: number, addr: PageAddress, value: string): void {
  tab(tabId).username = { value, origin: addr.origin, at: Date.now() };
}

/** The address typed on the step before, on the same origin. */
export function recentUsername(tabId: number, addr: PageAddress): string {
  const u = peekTab(tabId)?.username;
  return u && u.origin === addr.origin && Date.now() - u.at < USERNAME_MS ? u.value : "";
}

export function captured(tabId: number, frame: FrameInfo, kind: FormKind, username: string, password: string, sure: boolean): void {
  const t = tab(tabId);
  forget(tabId);
  let name = username || recentUsername(tabId, frame.addr);
  if (!name && t.lastFill && t.lastFill.origin === frame.addr.origin) name = t.lastFill.username;
  t.capture = { kind, username: name, password, addr: frame.addr, documentId: frame.documentId, at: Date.now(), sure, check: null, saved: null };
  timers.set(
    tabId,
    setTimeout(() => forget(tabId), KEEP_MS),
  );
}

/** The capturing page saw its form go away without a reload, with no error and no form like it in its place. */
export function succeeded(tabId: number, documentId: string): void {
  const c = peekTab(tabId)?.capture;
  if (c && !c.check && c.documentId === documentId) void evaluate(tabId, c, true);
}

/** The capturing page showed an error or the same form again. */
export function failed(tabId: number, documentId: string): void {
  const c = peekTab(tabId)?.capture;
  if (c && !c.check && c.documentId === documentId) forget(tabId);
}

/** A new top document after a capture: the page a login leads to, or the same form again. */
export function topLoaded(tabId: number, top: FrameInfo): void {
  const c = peekTab(tabId)?.capture;
  if (!c || c.documentId === top.documentId) return;
  if (c.check) {
    showBar(tabId, c);
    return;
  }
  clearTimeout(settling.get(tabId));
  settling.set(
    tabId,
    setTimeout(() => {
      settling.delete(tabId);
      settle(tabId, c);
    }, SETTLE_MS),
  );
}

/** Judged from what the new page shows once it had time to draw. */
function settle(tabId: number, c: Capture) {
  const t = peekTab(tabId);
  const top = t?.frames.get(0);
  if (!top || t?.capture !== c || c.check) return;
  const again = top.forms.includes(c.kind);
  if (again && c.kind !== "change" && top.addr.origin === c.addr.origin) {
    forget(tabId);
    return;
  }
  // A settings page often shows its form again after a change that worked, and some sites ask to sign in after one.
  void evaluate(tabId, c, top.forms.length === 0);
}

async function evaluate(tabId: number, c: Capture, outcomeSure: boolean) {
  let r;
  try {
    r = await client.request("check", { url: c.addr.url, username: c.username, password: c.password });
  } catch {
    if (peekTab(tabId)?.capture === c) forget(tabId);
    return;
  }
  if (peekTab(tabId)?.capture !== c) return;
  if (r.action === "none") {
    forget(tabId);
    return;
  }
  c.check = { action: r.action, title: r.title, auto: r.auto, ...(r.id ? { id: r.id } : {}) };
  if (r.auto && c.sure && outcomeSure && mayShow(tabId, c) && (await saveNow(tabId, c))) return;
  showBar(tabId, c);
}

function mayShow(tabId: number, c: Capture): boolean {
  const top = peekTab(tabId)?.frames.get(0);
  return !!top && barMayShow({ ...c.addr, at: c.at }, top.addr, Date.now());
}

/** One automatic save per page load. The app checks its own rules again and says `busy` when they do not hold. */
async function saveNow(tabId: number, c: Capture): Promise<boolean> {
  const t = tab(tabId);
  if (t.autoSaved.has(c.documentId)) return false;
  t.autoSaved.add(c.documentId);
  if (t.autoSaved.size > 50) t.autoSaved.delete(t.autoSaved.values().next().value!);
  try {
    const { id } = await client.request("save", { ...saveArgs(c), auto: true });
    c.password = "";
    c.saved = { id, at: Date.now() };
    if (peekTab(tabId)?.capture === c) showBar(tabId, c);
    return true;
  } catch {
    return false;
  }
}

function saveArgs(c: Capture) {
  return {
    url: c.addr.url,
    title: c.check?.title || c.addr.host,
    username: c.username,
    password: c.password,
    ...(c.check?.action === "update" && c.check.id ? { id: c.check.id } : {}),
  };
}

function showBar(tabId: number, c: Capture) {
  const top = peekTab(tabId)?.frames.get(0);
  if (!top || !c.check || !mayShow(tabId, c)) return;
  const base = { host: c.addr.host, username: c.username, title: c.check.title };
  let msg: WorkerMessage;
  if (c.saved) {
    const left = SAVED_MS - (Date.now() - c.saved.at);
    if (left < 1000) return;
    msg = { t: "bar", action: "saved", ...base, ms: Math.round(left) };
  } else {
    msg = { t: "bar", action: c.check.action, ...base };
  }
  chrome.tabs.sendMessage(tabId, msg, { frameId: 0, documentId: top.documentId }).catch(() => undefined);
}

export async function answer(tabId: number, choice: BarChoice): Promise<{ ok: boolean; error?: string }> {
  const c = peekTab(tabId)?.capture;
  if (!c?.check) return { ok: false, error: "invalid" };
  if (choice === "dismiss") {
    forget(tabId);
    return { ok: true };
  }
  try {
    if (choice === "undo") {
      if (!c.saved || Date.now() - c.saved.at > UNDO_MS) return { ok: false, error: "invalid" };
      await client.request("undo", { id: c.saved.id });
    } else {
      if (c.saved) return { ok: false, error: "invalid" };
      await client.request("save", saveArgs(c));
    }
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
