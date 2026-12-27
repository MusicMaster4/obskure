import { isTauri } from "@tauri-apps/api/core";

export const native = isTauri();

/** Window controls. In the browser preview they do nothing. */
export async function windowControl(action: "minimize" | "toggleMaximize" | "close"): Promise<void> {
  if (!native) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow()[action]();
}

export async function watchMaximized(onChange: (maximized: boolean) => void): Promise<() => void> {
  if (!native) return () => {};
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const win = getCurrentWindow();
  onChange(await win.isMaximized());
  return win.onResized(async () => onChange(await win.isMaximized()));
}
