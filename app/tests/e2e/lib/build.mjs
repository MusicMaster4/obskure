// Builds what the end-to-end runs need, skipping the UI when app/dist is newer than its
// sources. The app embeds app/dist, so a stale one would test old pages.
import { execFileSync } from "node:child_process";
import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { TARGET } from "./app.mjs";

const root = fileURLToPath(new URL("../../../..", import.meta.url));

function newest(dir) {
  let latest = 0;
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    const info = statSync(path);
    latest = Math.max(latest, info.isDirectory() ? newest(path) : info.mtimeMs);
  }
  return latest;
}

const run = (cmd, args, cwd = root) => execFileSync(cmd, args, { cwd, stdio: "inherit", env: { ...process.env, CARGO_TARGET_DIR: TARGET } });

export function buildUi() {
  let built = 0;
  try {
    built = statSync(join(root, "app", "dist", "index.html")).mtimeMs;
  } catch {}
  const sources = [join(root, "app", "src"), join(root, "packages", "ui", "src")];
  if (sources.some((d) => newest(d) > built)) run("bun", ["run", "build"], join(root, "app"));
}

export function buildExtension() {
  run("bun", ["scripts/build.mjs"], join(root, "extension"));
}

/// The debug app with its pages embedded, plus whatever else is asked for.
export function buildApp(extra = []) {
  run("cargo", ["build", "-q", "-p", "obskure", "--features", "tauri/custom-protocol", "--bin", "obskure", ...extra]);
}

export function buildHost() {
  run("cargo", ["build", "-q", "-p", "obskure-host"]);
}
