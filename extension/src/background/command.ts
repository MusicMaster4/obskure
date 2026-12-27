/**
 * The shortcut, Ctrl+Shift+L unless the owner changed it in Chrome. It acts
 * like a click in the popup: on the frame the popup would fill, with the
 * address Chrome reports for that frame, and the app checks it again.
 *
 *  - Signup form: the default email, or what is already typed, and a strong password.
 *  - Login form: the saved login when exactly one matches exactly, else the menu.
 */
import { parseCommandReply, type WorkerMessage } from "../shared/messages";
import { client, demand } from "./app";
import { fillSaved, sendFill } from "./fill";
import { generateFor } from "./generate";
import { COMMAND, defaultEmail } from "./signup";
import { framesMatches } from "./sites";
import { fillTarget, peekTab } from "./tabs";

export async function onCommand(name: string, tabId: number | undefined): Promise<void> {
  if (name !== COMMAND || tabId === undefined) return;
  // A key press of the owner's, like a click: it may start the app again after it quit.
  await demand(true);
  const t = peekTab(tabId);
  const target = t && fillTarget(t);
  if (!t || !target) return;
  const to = { frameId: target.frameId, documentId: target.documentId };
  const ask: WorkerMessage = { t: "command" };
  const r = parseCommandReply(await chrome.tabs.sendMessage(tabId, ask, to).catch(() => null));
  if (!r || r.form === "none") return;
  const openMenu = () => chrome.tabs.sendMessage(tabId, { t: "open-menu" } satisfies WorkerMessage, to).catch(() => undefined);
  await client.settled(5000);
  if (client.current.state !== "ready") return void openMenu();
  try {
    const items = r.form === "otp" ? [] : await framesMatches(tabId, t, target);
    // Unsure about a signup form that has logins saved: it may well be a login form.
    const signup = r.form === "signup" && (r.sure || items.length === 0);
    if (signup) {
      const username = r.typed ? undefined : ((await defaultEmail(target)) ?? undefined);
      const password = await generateFor(target.addr.url, r.length, r.symbols);
      await sendFill(tabId, target, { t: "fill", auto: false, mode: "signup", username, password });
      return;
    }
    const only = items.length === 1 && items[0]!.exact ? items[0]! : null;
    if (r.form === "login" && only) await fillSaved(tabId, target, only.id);
    else await openMenu();
  } catch {
    // The page moved on or the app said no.
  }
}
