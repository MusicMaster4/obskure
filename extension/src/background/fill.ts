/** Fills that start outside the page: the popup and the shortcut. Same frame, same address rules. */
import type { WorkerMessage } from "../shared/messages";
import { client } from "./app";
import { ClientError } from "./ops";
import { tab, type FrameInfo } from "./tabs";

export async function sendFill(tabId: number, target: FrameInfo, msg: WorkerMessage): Promise<void> {
  const r: unknown = await chrome.tabs.sendMessage(tabId, msg, { frameId: target.frameId, documentId: target.documentId });
  if (!(typeof r === "object" && r !== null && (r as { filled?: unknown }).filled === true)) throw new ClientError("not_found");
}

/** A saved login into `target`. The app checks the frame's own address against the item again. */
export async function fillSaved(tabId: number, target: FrameInfo, id: string): Promise<void> {
  const c = await client.request("fill", { id, url: target.addr.url });
  tab(tabId).lastFill = { id, username: c.username, origin: target.addr.origin, at: Date.now() };
  await sendFill(tabId, target, { t: "fill", auto: false, mode: "login", username: c.username, password: c.password });
}
