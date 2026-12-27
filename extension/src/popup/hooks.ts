import { useEffect, useState } from "react";
import type { PopupStatus } from "../shared/messages";
import type { Worker } from "./worker";

export function useStatus(worker: Worker): PopupStatus | null {
  const [status, setStatus] = useState<PopupStatus | null>(null);
  useEffect(() => worker.onStatus(setStatus), [worker]);
  return status;
}

export function useTab(worker: Worker): number | null | undefined {
  const [tab, setTab] = useState<number | null | undefined>(undefined);
  useEffect(() => {
    let live = true;
    worker
      .tabId()
      .then((id) => live && setTab(id))
      .catch(() => live && setTab(null));
    return () => {
      live = false;
    };
  }, [worker]);
  return tab;
}

/** Window-level shortcuts. Handlers get the event and return true when they used it. */
export function useKeys(handler: (e: KeyboardEvent) => boolean, deps: unknown[]): void {
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if (handler(e)) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, deps);
}
