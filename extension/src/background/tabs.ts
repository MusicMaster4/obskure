/**
 * What the worker knows about each tab, in memory only. Built from messages
 * the content scripts send, with addresses taken from `sender.url`.
 */
import type { PageAddress } from "../shared/url";
import type { MatchItem } from "./ops";

export interface FrameInfo {
  frameId: number;
  documentId: string;
  addr: PageAddress;
  fields: boolean;
  visible: boolean;
  loginShown: boolean;
  /** Ids this document was shown in a menu, the only ones it may ask to fill. */
  offered: Set<string>;
  autofills: number;
}

export interface Capture {
  kind: "login" | "signup" | "change";
  username: string;
  password: string;
  addr: PageAddress;
  documentId: string;
  at: number;
  /** Set once the app answered `check`. */
  check: { action: "save" | "update"; id?: string; title: string } | null;
}

export interface TabInfo {
  frames: Map<number, FrameInfo>;
  /** Frame of the last focused login field. */
  focus: number | null;
  matches: { url: string; items: MatchItem[] } | null;
  capture: Capture | null;
  /** First step of a two-step login. */
  username: { value: string; origin: string; at: number } | null;
  /** Last item filled by a click, offered first afterwards. */
  lastFill: { id: string; username: string; origin: string; at: number } | null;
}

const tabs = new Map<number, TabInfo>();

export function tab(tabId: number): TabInfo {
  let t = tabs.get(tabId);
  if (!t) {
    t = { frames: new Map(), focus: null, matches: null, capture: null, username: null, lastFill: null };
    tabs.set(tabId, t);
  }
  return t;
}

export function peekTab(tabId: number): TabInfo | undefined {
  return tabs.get(tabId);
}

export function dropTab(tabId: number): void {
  const t = tabs.get(tabId);
  if (t?.capture) t.capture.password = "";
  tabs.delete(tabId);
}

export function allTabs(): IterableIterator<[number, TabInfo]> {
  return tabs.entries();
}

/** A frame report from a document we have not seen replaces what we knew about that frame. */
export function frameFor(t: TabInfo, frameId: number, documentId: string, addr: PageAddress): { frame: FrameInfo; fresh: boolean } {
  const known = t.frames.get(frameId);
  if (known && known.documentId === documentId) {
    known.addr = addr;
    return { frame: known, fresh: false };
  }
  const frame: FrameInfo = { frameId, documentId, addr, fields: false, visible: false, loginShown: false, offered: new Set(), autofills: 0 };
  t.frames.set(frameId, frame);
  if (frameId === 0) {
    // A new top document: child frames from the old one are gone.
    for (const id of [...t.frames.keys()]) if (id !== 0) t.frames.delete(id);
    t.matches = null;
    t.focus = null;
  }
  return { frame, fresh: true };
}

/** Where a fill from the popup goes: the focused login field's frame, else the top frame, else any frame with fields. */
export function fillTarget(t: TabInfo): FrameInfo | null {
  const focused = t.focus !== null ? t.frames.get(t.focus) : undefined;
  if (focused?.fields) return focused;
  const top = t.frames.get(0);
  if (top?.fields) return top;
  for (const f of t.frames.values()) if (f.fields) return f;
  return null;
}
