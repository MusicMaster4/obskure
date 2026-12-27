/**
 * Prints the notes for a release: the commit subjects since the previous
 * release of the same channel. A beta counts from the previous release of
 * either channel, a stable release from the previous stable one.
 *
 *   bun scripts/release-notes.mjs --version 1.2.3 > notes.md
 */
import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { compareVersions, parseVersion } from "./lib/version.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const MAX_LINES = 30;

/** The newest tag below `version` that this channel counts from, or null. */
export function previousTag(tags, version) {
  const target = parseVersion(version);
  if (!target) throw new Error(`not a release version: ${version}`);
  let best = null;
  for (const tag of tags) {
    const v = parseVersion(tag);
    if (!v || !tag.startsWith("v")) continue;
    if (target.channel === "stable" && v.channel !== "stable") continue;
    if (compareVersions(v, target) >= 0) continue;
    if (!best || compareVersions(v, best.v) > 0) best = { tag, v };
  }
  return best?.tag ?? null;
}

export function formatNotes(subjects) {
  const lines = subjects.map((s) => s.trim()).filter(Boolean);
  if (lines.length === 0) return "Maintenance release.";
  const shown = lines.slice(0, MAX_LINES).map((s) => `- ${s}`);
  if (lines.length > MAX_LINES) shown.push(`- and ${lines.length - MAX_LINES} more`);
  return shown.join("\n");
}

function git(args) {
  return execFileSync("git", args, { cwd: ROOT, encoding: "utf8" });
}

if (import.meta.main) {
  try {
    const i = process.argv.indexOf("--version");
    const version = i > 0 ? process.argv[i + 1] : undefined;
    if (!version) throw new Error("--version is required");
    const tags = git(["tag", "--list"]).split("\n").map((t) => t.trim()).filter(Boolean);
    const from = previousTag(tags, version);
    const range = from ? [`${from}..HEAD`] : ["HEAD"];
    const subjects = git(["log", "--no-merges", "--format=%s", ...range]).split("\n");
    console.log(formatNotes(subjects));
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
