/** Who sent a runtime message, as far as Chrome vouches for it. */
import { pageAddress } from "../shared/url";

export interface ContentSender {
  tabId: number;
  frameId: number;
  documentId: string;
  url: string;
}

/**
 * Only our own content scripts, in a web page with a real tab, shown to the
 * person now. The document's origin must be the one its address names: a
 * sandboxed document (CSP sandbox or an iframe sandbox) has an opaque origin
 * and may hold anyone's markup, even when served from the site's own address.
 */
export function contentSender(s: chrome.runtime.MessageSender, extensionId: string): ContentSender | null {
  if (s.id !== extensionId) return null;
  if (!s.tab || typeof s.tab.id !== "number" || s.tab.id < 0) return null;
  if (typeof s.frameId !== "number" || s.frameId < 0) return null;
  if (typeof s.documentId !== "string" || !s.documentId) return null;
  if (s.documentLifecycle !== undefined && s.documentLifecycle !== "active") return null;
  if (typeof s.url !== "string") return null;
  const addr = pageAddress(s.url);
  if (!addr || s.origin !== addr.origin) return null;
  return { tabId: s.tab.id, frameId: s.frameId, documentId: s.documentId, url: s.url };
}
