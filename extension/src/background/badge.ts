/** Toolbar button: the moon is full while the vault is open, new otherwise. Per tab, the number of logins for the page. */
import type { ConnState } from "../shared/messages";

const icon = (phase: "full" | "new") => ({ 16: `icons/${phase}-16.png`, 32: `icons/${phase}-32.png` });

const TITLES: Record<ConnState, string> = {
  idle: "Obskure",
  connecting: "Obskure",
  missing: "Obskure: app not installed",
  offline: "Obskure: app not running",
  locked: "Obskure: locked",
  unpaired: "Obskure: not connected",
  pairing: "Obskure: connecting",
  ready: "Obskure",
};

let shown: ConnState | null = null;

export function showState(state: ConnState): void {
  if (state === shown) return;
  shown = state;
  chrome.action.setIcon({ path: icon(state === "ready" ? "full" : "new") }).catch(() => undefined);
  chrome.action.setTitle({ title: TITLES[state] }).catch(() => undefined);
}

export function initBadge(): void {
  chrome.action.setBadgeBackgroundColor({ color: "#f2dfb3" }).catch(() => undefined);
  chrome.action.setBadgeTextColor({ color: "#1a1620" }).catch(() => undefined);
}

export function setCount(tabId: number, count: number): void {
  chrome.action.setBadgeText({ tabId, text: count > 0 ? String(Math.min(count, 99)) : "" }).catch(() => undefined);
}
