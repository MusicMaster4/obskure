/** The one link to the app, and the rules for keeping it. */
import type { ConnState } from "../shared/messages";
import { Client, type ClientStatus, type Push } from "./client";
import { nativeTransport } from "./native";
import { Reconnect } from "./reconnect";
import { loadRetry, pairingStore, saveRetry } from "./store";
import { onDiskVersion } from "./update";

const ALARM = "reconnect";
const ANSWERED: readonly ConnState[] = ["locked", "unpaired", "pairing", "ready"];

type Listener<T> = (v: T) => void;
const statusListeners = new Set<Listener<ClientStatus>>();
const pushListeners = new Set<Listener<Push>>();

export const runningVersion = chrome.runtime.getManifest().version_name ?? chrome.runtime.getManifest().version;

let timer: ReturnType<typeof setTimeout> | undefined;

export const client: Client = new Client({
  transport: nativeTransport,
  store: pairingStore,
  version: runningVersion,
  onStatus: (s) => {
    if (ANSWERED.includes(s.state)) reconnect.answered();
    statusListeners.forEach((f) => f(s));
  },
  onPush: (p) => pushListeners.forEach((f) => f(p)),
  onDiskVersion: (ext) => void onDiskVersion(ext, runningVersion),
  onLinkEnd: (end) => reconnect.linkEnded(end),
});

export const reconnect: Reconnect = new Reconnect({
  connect: () => client.connect(),
  connected: () => client.connected,
  now: () => Date.now(),
  persist: saveRetry,
  schedule: (at) => {
    clearTimeout(timer);
    chrome.alarms.clear(ALARM).catch(() => undefined);
    if (at === null) return;
    // The timeout covers short waits while the worker is awake; the alarm survives suspension.
    timer = setTimeout(() => reconnect.fire(), Math.max(0, at - Date.now()));
    chrome.alarms.create(ALARM, { when: Math.max(at, Date.now() + 30_000) }).catch(() => undefined);
  },
});

export function onAlarm(name: string): void {
  if (name === ALARM) reconnect.fire();
}

let restored: Promise<void> | null = null;

/** Picks up the retry state of a previous worker. Safe to call often. */
export function restore(): Promise<void> {
  restored ??= loadRetry()
    .then((s) => {
      if (s) reconnect.restore(s);
    })
    .catch(() => undefined);
  return restored;
}

/** Something wants the app. A click in the extension passes `force`. */
export async function demand(force: boolean): Promise<void> {
  await restore();
  reconnect.demand(force);
}

export function onStatus(f: Listener<ClientStatus>): void {
  statusListeners.add(f);
}

export function onPush(f: Listener<Push>): void {
  pushListeners.add(f);
}
