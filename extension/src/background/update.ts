/**
 * One update moves both: when the app reports another extension version on
 * disk, reload to pick up the new files. Once per version, so a folder that
 * does not match can never cause a reload loop.
 */
import { reloadedFor, setReloadedFor } from "./store";

let busy = false;

export async function onDiskVersion(disk: string, running: string): Promise<void> {
  if (disk === running || busy) return;
  busy = true;
  try {
    if ((await reloadedFor()) === disk) return;
    await setReloadedFor(disk);
    chrome.runtime.reload();
  } finally {
    busy = false;
  }
}
