/**
 * Stamps a resolved version onto every place that carries one. The workflow
 * runs it on a throwaway checkout; nothing is committed.
 *
 *   bun scripts/apply-version.mjs --version 1.2.3-testing.4 [--channel testing]
 *
 * Touches every workspace package.json (the extension build derives its
 * manifest version from extension/package.json), tauri.conf.json, the
 * workspace Cargo.toml, the version requirements between our own crates and
 * our entries in Cargo.lock. The channel is implied by the version: a build
 * only ever knows its own.
 */
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { channelOf, parseVersion } from "./lib/version.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TAURI_CONFIG = "app/src-tauri/tauri.conf.json";

export function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--version" || arg === "--channel") {
      const value = argv[++i];
      if (value === undefined) throw new Error(`${arg} needs a value`);
      args[arg.slice(2)] = value;
    } else throw new Error(`unknown argument: ${arg}`);
  }
  if (!args.version || !parseVersion(args.version) || args.version.startsWith("v")) {
    throw new Error(`--version must be X.Y.Z or X.Y.Z-testing.N, got: ${args.version}`);
  }
  const implied = channelOf(args.version);
  if (args.channel && args.channel !== implied) {
    throw new Error(`version ${args.version} belongs to the ${implied} channel, not ${args.channel}`);
  }
  args.channel = implied;
  return args;
}

/** Replaces `version` in one TOML table, keeping every other byte. */
export function withTableVersion(text, table, version) {
  const eol = text.includes("\r\n") ? "\r\n" : "\n";
  let inside = false;
  let done = false;
  const lines = text.split(eol).map((line) => {
    const header = /^\s*\[([^\]]+)\]\s*(#.*)?$/.exec(line);
    if (header) inside = header[1].trim() === table;
    else if (inside && !done && /^\s*version\s*=/.test(line)) {
      done = true;
      return line.replace(/^(\s*version\s*=\s*)"[^"]*"/, `$1"${version}"`);
    }
    return line;
  });
  if (!done) throw new Error(`no version in [${table}]`);
  return lines.join(eol);
}

/**
 * Path dependencies on our own crates carry a version requirement that must
 * match the new version, or cargo refuses to resolve.
 */
export function withPathDependencyVersions(text, crates, version) {
  const names = crates.map((c) => c.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|");
  const inline = new RegExp(`^\\s*(?:${names})\\s*=\\s*\\{.*\\bpath\\s*=`);
  const table = new RegExp(`^\\s*\\[(?:.*\\.)?(?:dev-|build-)?dependencies\\.(?:${names})\\]\\s*$`);
  const eol = text.includes("\r\n") ? "\r\n" : "\n";
  const lines = text.split(eol);
  for (let i = 0; i < lines.length; i += 1) {
    if (inline.test(lines[i])) {
      lines[i] = lines[i].replace(/(\bversion\s*=\s*")[^"]*(")/, `$1${version}$2`);
      continue;
    }
    // Table form: [dependencies.obskure-core] with `path` and `version` keys.
    if (!table.test(lines[i])) continue;
    let end = i + 1;
    while (end < lines.length && !/^\s*\[/.test(lines[end])) end += 1;
    if (!lines.slice(i + 1, end).some((l) => /^\s*path\s*=/.test(l))) continue;
    for (let j = i + 1; j < end; j += 1) lines[j] = lines[j].replace(/^(\s*version\s*=\s*")[^"]*(")/, `$1${version}$2`);
  }
  return lines.join(eol);
}

/** Rewrites the version of each named `[[package]]` entry in Cargo.lock. */
export function withLockVersions(text, crates, version) {
  let out = text;
  for (const crate of crates) {
    const pattern = new RegExp(`(\\[\\[package\\]\\]\\r?\\nname = "${crate}"\\r?\\nversion = ")[^"]*(")`);
    if (!pattern.test(out)) throw new Error(`crate ${crate} not found in Cargo.lock`);
    out = out.replace(pattern, `$1${version}$2`);
  }
  return out;
}

/** Workspace member folders, with `dir/*` globs expanded. */
export function expandWorkspaces(root, patterns) {
  return patterns.flatMap((pattern) => {
    if (!pattern.endsWith("/*")) return [pattern];
    const dir = pattern.slice(0, -2);
    return readdirSync(path.join(root, dir), { withFileTypes: true })
      .filter((entry) => entry.isDirectory() && existsSync(path.join(root, dir, entry.name, "package.json")))
      .map((entry) => `${dir}/${entry.name}`)
      .sort();
  });
}

function readJson(root, file) {
  return JSON.parse(readFileSync(path.join(root, file), "utf8"));
}

function writeJson(root, file, value) {
  writeFileSync(path.join(root, file), `${JSON.stringify(value, null, 2)}\n`);
}

function editText(root, file, edit) {
  const abs = path.join(root, file);
  writeFileSync(abs, edit(readFileSync(abs, "utf8")));
}

/** Members of the Cargo workspace and the crate names they define. */
export function cargoMembers(root) {
  const workspace = Bun.TOML.parse(readFileSync(path.join(root, "Cargo.toml"), "utf8"));
  return workspace.workspace.members.map((dir) => {
    const manifest = Bun.TOML.parse(readFileSync(path.join(root, dir, "Cargo.toml"), "utf8"));
    return { dir, name: manifest.package.name };
  });
}

export function applyVersion(root, version) {
  const touched = [];
  const rootPackage = readJson(root, "package.json");
  for (const dir of [".", ...expandWorkspaces(root, rootPackage.workspaces ?? [])]) {
    const file = dir === "." ? "package.json" : `${dir}/package.json`;
    writeJson(root, file, { ...readJson(root, file), version });
    touched.push(file);
  }

  writeJson(root, TAURI_CONFIG, { ...readJson(root, TAURI_CONFIG), version });
  touched.push(TAURI_CONFIG);

  editText(root, "Cargo.toml", (text) => withTableVersion(text, "workspace.package", version));
  touched.push("Cargo.toml");
  const members = cargoMembers(root);
  const crates = members.map((m) => m.name);
  for (const member of members) {
    const file = `${member.dir}/Cargo.toml`;
    editText(root, file, (text) => withPathDependencyVersions(text, crates, version));
    touched.push(file);
  }
  editText(root, "Cargo.lock", (text) => withLockVersions(text, crates, version));
  touched.push("Cargo.lock");
  if (!touched.includes("extension/package.json")) throw new Error("extension/package.json is not a workspace package");
  return touched;
}

if (import.meta.main) {
  try {
    const { version, channel } = parseArgs(process.argv.slice(2));
    const touched = applyVersion(ROOT, version);
    console.log(`version ${version} (${channel}) applied to:\n  ${touched.join("\n  ")}`);
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
