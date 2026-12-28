/**
 * Writes release.json for one release and, with --sign, release.json.sig.
 *
 *   bun scripts/release-manifest.mjs --version 1.2.3 --installer dir/Obskure_1.2.3_x64-setup.exe \
 *     --out dir [--notes-file notes.md] [--date 2026-01-01T00:00:00Z] [--sign] [--public-key RW...]
 *
 * Signing runs `tauri signer sign` with TAURI_SIGNING_PRIVATE_KEY and
 * TAURI_SIGNING_PRIVATE_KEY_PASSWORD from the environment, then publishes the
 * plain minisign text the app's verifier reads and checks it against the
 * public key the app ships with (docs/IDS.md). A key that does not match
 * fails here instead of in every installed app.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { unwrapTauriSignature, verify } from "./lib/minisign.mjs";
import { channelOf, parseVersion } from "./lib/version.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const MANIFEST = "release.json";
export const SIGNATURE = "release.json.sig";
const NOTES_MAX = 4000;

/** The update key from docs/IDS.md, the one compiled into the app. */
export function idsPublicKey(idsText) {
  const row = idsText.split(/\r?\n/).find((line) => /^\|\s*Update public key/i.test(line));
  const key = row && /`(RW[A-Za-z0-9+/=]+)`/.exec(row)?.[1];
  if (!key) throw new Error("docs/IDS.md has no update public key row");
  return key;
}

export function parseArgs(argv) {
  const args = { sign: false };
  const valued = new Set(["--version", "--installer", "--apk", "--out", "--notes-file", "--date", "--public-key"]);
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (valued.has(arg)) {
      const value = argv[++i];
      if (value === undefined) throw new Error(`${arg} needs a value`);
      args[arg.slice(2).replace(/-(\w)/g, (_, c) => c.toUpperCase())] = value;
    } else if (arg === "--sign") args.sign = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  if (!args.version || !parseVersion(args.version) || args.version.startsWith("v")) {
    throw new Error(`--version must be X.Y.Z or X.Y.Z-testing.N, got: ${args.version}`);
  }
  if (!args.installer) throw new Error("--installer is required");
  if (!args.out) throw new Error("--out is required");
  if (args.date !== undefined && Number.isNaN(Date.parse(args.date))) throw new Error(`--date is not a date: ${args.date}`);
  return args;
}

export function cleanNotes(text) {
  const notes = String(text ?? "").replace(/\r\n/g, "\n").trim();
  return notes.length > NOTES_MAX ? `${notes.slice(0, NOTES_MAX - 1).trimEnd()}\u2026` : notes;
}

export function describeInstaller(file) {
  const bytes = readFileSync(file);
  const name = path.basename(file);
  // The same rule as check_manifest in crates/core/src/update.rs, so the app never refuses a release.
  if (!/^[A-Za-z0-9_-][A-Za-z0-9._-]{0,250}\.exe$/.test(name)) throw new Error(`installer name is not a plain .exe name: ${name}`);
  if (bytes.length === 0) throw new Error("installer is empty");
  return { name, size: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
}

/** Key order follows docs/ARCHITECTURE.md. */
export function buildManifest({ version, notes, date, installer }) {
  const channel = channelOf(version);
  if (!channel) throw new Error(`not a release version: ${version}`);
  return {
    version,
    channel,
    tag: `v${version}`,
    notes: cleanNotes(notes),
    pub_date: new Date(date).toISOString().replace(/\.\d{3}Z$/, "Z"),
    installer: { name: installer.name, size: installer.size, sha256: installer.sha256 },
  };
}

function tauriCli() {
  return path.join(ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js");
}

/** Signs `file` with the Tauri CLI and returns the minisign text. */
export function signFile(file, version, { env = process.env, cli = tauriCli() } = {}) {
  if (!env.TAURI_SIGNING_PRIVATE_KEY) throw new Error("TAURI_SIGNING_PRIVATE_KEY is not set");
  const tauriSig = `${file}.sig`;
  rmSync(tauriSig, { force: true });
  // The key stays in the environment so it never shows in a process list.
  const result = spawnSync(process.execPath, [cli, "signer", "sign", "--app-version", version, file], {
    env: { ...env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "" },
    encoding: "utf8",
  });
  if (result.status !== 0) throw new Error(`tauri signer sign failed (exit ${result.status})\n${result.stderr ?? ""}`.trim());
  return unwrapTauriSignature(readFileSync(tauriSig, "utf8"));
}

export function writeRelease(args, { env = process.env, idsText, cli } = {}) {
  const installer = describeInstaller(args.installer);
  const notes = args.notesFile ? readFileSync(args.notesFile, "utf8") : "";
  const manifest = buildManifest({ version: args.version, notes, date: args.date ?? Date.now(), installer });
  if (args.apk) {
    const name = manifest.channel === "testing" ? "obskure-testing.apk" : "obskure.apk";
    const bytes = readFileSync(args.apk);
    if (path.basename(args.apk) !== name || !bytes.length) throw new Error("Wrong APK for channel");
    manifest.android = { name, size: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
  }
  const manifestPath = path.join(args.out, MANIFEST);
  const signaturePath = path.join(args.out, SIGNATURE);
  const body = `${JSON.stringify(manifest, null, 2)}\n`;
  writeFileSync(manifestPath, body);
  if (!args.sign) return { manifest, manifestPath };

  const publicKey = args.publicKey ?? idsPublicKey(idsText ?? readFileSync(path.join(ROOT, "docs", "IDS.md"), "utf8"));
  try {
    const text = signFile(manifestPath, args.version, { env, cli });
    const { trustedComment } = verify(Buffer.from(body), text, publicKey);
    writeFileSync(signaturePath, text);
    return { manifest, manifestPath, signaturePath, trustedComment };
  } catch (error) {
    // The Tauri CLI writes its own encoding to the same path; never leave it behind.
    rmSync(signaturePath, { force: true });
    throw error;
  }
}

if (import.meta.main) {
  try {
    const args = parseArgs(process.argv.slice(2));
    const result = writeRelease(args);
    console.log(JSON.stringify(result.manifest, null, 2));
    if (result.signaturePath) console.log(`signed and verified: ${result.trustedComment}`);
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
