/**
 * The default email bar and the address list. The default email goes to a
 * page only when its top frame shows a signup form: once per document, a few
 * times per site, never on a site where the owner closed the bar, and only
 * over https. Nothing of it is decided by what the page says about itself.
 */
import type { Address } from "../shared/messages";
import { isLoopback, siteKey, type PageAddress } from "../shared/url";
import { client } from "./app";
import { matches } from "./sites";
import { loadSignupState, saveSignupState, type SignupState } from "./store";
import type { FrameInfo } from "./tabs";

export const COMMAND = "fill";
const WINDOW_MS = 10 * 60_000;
const PER_SITE = 3;
const ADDRESSES = 4;

let state: Promise<SignupState> | null = null;
const load = () => (state ??= loadSignupState());

const secure = (a: PageAddress) => a.https || isLoopback(a.host);

/** The shortcut as Chrome has it now, "" when the owner removed it. */
async function shortcut(): Promise<string> {
  try {
    const all = await chrome.commands.getAll();
    return all.find((c) => c.name === COMMAND)?.shortcut ?? "";
  } catch {
    return "";
  }
}

export async function signupBar(frame: FrameInfo): Promise<{ email?: string; keys?: string }> {
  if (frame.frameId !== 0 || frame.signupAsked) return {};
  frame.signupAsked = true;
  if (!secure(frame.addr) || client.current.state !== "ready") return {};
  const site = siteKey(frame.addr.host);
  const s = await load();
  if (s.closed.includes(site)) return {};
  const now = Date.now();
  const recent = (s.shown[site] ?? []).filter((at) => now - at < WINDOW_MS);
  if (recent.length >= PER_SITE) return {};
  let email: string | null;
  try {
    email = (await client.request("emails", { url: frame.addr.url })).default;
  } catch {
    // Locked, or an app from before the default email.
    return {};
  }
  if (!email) return {};
  s.shown[site] = [...recent, now];
  saveSignupState(s);
  return { email, keys: await shortcut() };
}

export async function closeSignup(frame: FrameInfo): Promise<void> {
  if (frame.frameId !== 0) return;
  const s = await load();
  const site = siteKey(frame.addr.host);
  if (!s.closed.includes(site)) s.closed.push(site);
  saveSignupState(s);
}

/** The default first, then the addresses used most, four in all. On a login form, only when nothing is saved for it. */
export async function addresses(frame: FrameInfo, login: boolean): Promise<Address[]> {
  if (frame.frameId !== 0 || !secure(frame.addr) || client.current.state !== "ready") return [];
  try {
    if (login && (await matches(frame.addr.url)).length > 0) return [];
    const r = await client.request("emails", { url: frame.addr.url });
    const out: Address[] = r.default ? [{ address: r.default, default: true }] : [];
    for (const e of r.emails) out.push({ address: e, default: false });
    return out.slice(0, ADDRESSES);
  } catch {
    return [];
  }
}

/** The default email for the shortcut on a signup form. */
export async function defaultEmail(frame: FrameInfo): Promise<string | null> {
  if (!secure(frame.addr)) return null;
  try {
    return (await client.request("emails", { url: frame.addr.url })).default;
  } catch {
    return null;
  }
}
