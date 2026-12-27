// A throwaway copy of what the installer lays down, and the native host registered for
// Playwright's Chromium only. Google Chrome reads Software\Google\Chrome, never this key.
import { execFileSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { TARGET } from "./app.mjs";

const repo = fileURLToPath(new URL("../../../..", import.meta.url));
export const EXT_ID = "hjeamaeppfbienbpfalmjlajogcadadp";
const HOST_NAME = "com.obskure.host";
const REG_KEY = `HKCU\\Software\\Chromium\\NativeMessagingHosts\\${HOST_NAME}`;
/** Folders made by this suite and by extension/tests/e2e carry one of these in their name. */
const MARKS = ["obskure-e2e-", "obskure-real-"];

/// `<dir>\obskure.exe`, `obskure-host.exe`, `com.obskure.host.json` and `extension\`,
/// as in C:\Program Files\Obskure.
export function install(dir) {
  mkdirSync(dir, { recursive: true });
  for (const exe of ["obskure.exe", "obskure-host.exe"]) copyFileSync(join(TARGET, "debug", exe), join(dir, exe));
  copyFileSync(join(repo, "app", "src-tauri", "windows", "com.obskure.host.json"), join(dir, `${HOST_NAME}.json`));
  cpSync(join(repo, "extension", "dist"), join(dir, "extension"), { recursive: true });
  return {
    dir,
    exe: join(dir, "obskure.exe"),
    extension: join(dir, "extension"),
    manifest: join(dir, `${HOST_NAME}.json`),
    /// What an update does to the extension folder: new files with a new version.
    bumpExtension(version) {
      const path = join(dir, "extension", "manifest.json");
      const manifest = JSON.parse(readFileSync(path, "utf8"));
      manifest.version = version;
      manifest.version_name = version;
      writeFileSync(path, JSON.stringify(manifest, null, 2));
    },
  };
}

function registered() {
  try {
    const out = execFileSync("reg", ["query", REG_KEY, "/ve"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
    return /REG_SZ\s+(.+)\s*$/m.exec(out)?.[1]?.trim() ?? "";
  } catch {
    return null;
  }
}

/// Points Chromium at `manifest`. Refuses to replace a registration that is not a test's,
/// or one whose test is still running (its folder still exists).
export function registerHost(manifest) {
  const existing = registered();
  if (existing !== null) {
    if (!MARKS.some((m) => existing.includes(m))) throw new Error(`${REG_KEY} points to ${existing}; not touching it`);
    if (existsSync(existing)) throw new Error(`another test run owns ${REG_KEY} (${existing})`);
  }
  execFileSync("reg", ["add", REG_KEY, "/ve", "/t", "REG_SZ", "/d", manifest, "/f"], { stdio: "ignore" });
}

export function unregisterHost(manifest) {
  if (registered() === manifest) execFileSync("reg", ["delete", REG_KEY, "/f"], { stdio: "ignore" });
}
