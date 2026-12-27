/**
 * Service worker. Every listener is registered synchronously at the top
 * level, so Chrome can wake a suspended worker for any of them.
 */
import { parseContentMessage, type WorkerMessage } from "../shared/messages";
import { client, demand, onAlarm, onPush, onStatus, restore } from "./app";
import { initBadge, setCount, showState } from "./badge";
import { onCommand } from "./command";
import { broadcast, onPopupConnect, popupStatus } from "./popup";
import { handleContent, refresh } from "./router";
import { contentSender } from "./sender";
import { closeBars, tabClosed } from "./saves";
import { clearCounts, forgetMatches } from "./sites";
import { forgetTop, restrictStorage } from "./store";
import { allTabs, dropTab } from "./tabs";

chrome.runtime.onMessage.addListener((raw: unknown, sender, sendResponse) => {
  const s = contentSender(sender, chrome.runtime.id);
  const m = s && parseContentMessage(raw);
  if (!s || !m) return false;
  handleContent(m, s)
    .then(sendResponse)
    .catch(() => sendResponse({ error: "invalid" }));
  return true;
});

chrome.runtime.onConnect.addListener(onPopupConnect);
chrome.commands.onCommand.addListener((name, tab) => void onCommand(name, tab?.id));
chrome.alarms.onAlarm.addListener((a) => onAlarm(a.name));

chrome.tabs.onRemoved.addListener((tabId) => {
  tabClosed(tabId);
  dropTab(tabId);
  forgetTop(tabId);
});

chrome.runtime.onStartup.addListener(() => void demand(false));
chrome.runtime.onInstalled.addListener(() => {
  void restrictStorage();
  void demand(false);
});

onStatus((s) => {
  showState(s.state);
  popupStatus(s);
  const msg: WorkerMessage = { t: "state", state: s.state };
  for (const [tabId, t] of allTabs()) {
    for (const f of t.frames.values()) {
      if (f.fields) chrome.tabs.sendMessage(tabId, msg, { frameId: f.frameId, documentId: f.documentId }).catch(() => undefined);
    }
  }
  if (s.state !== "ready") {
    forgetMatches();
    clearCounts();
    return;
  }
  for (const [tabId, t] of allTabs()) {
    for (const f of t.frames.values()) if (f.fields) void refresh(tabId, f);
  }
});

onPush((p) => {
  if (p.ev === "items") {
    forgetMatches();
    broadcast({ t: "items" });
    for (const [tabId, t] of allTabs()) {
      const top = t.frames.get(0);
      if (top?.fields) void refresh(tabId, top);
      else setCount(tabId, 0);
    }
  }
  if (p.ev === "locked") {
    for (const [tabId] of allTabs()) closeBars(tabId);
  }
});

initBadge();
showState(client.current.state);
void restrictStorage();
void restore();
