import type { Transport } from "./client";

export const HOST = "com.obskure.host";

/** A native messaging port. It keeps the service worker alive while it is open. */
export const nativeTransport: Transport = (h) => {
  const port = chrome.runtime.connectNative(HOST);
  port.onMessage.addListener((m: unknown) => h.message(m));
  port.onDisconnect.addListener(() => h.closed(chrome.runtime.lastError?.message));
  return {
    post: (frame) => port.postMessage(frame),
    close: () => port.disconnect(),
  };
};
