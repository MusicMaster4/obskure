/**
 * Packs the built extension into the zip attached to every release, from the
 * same folder the installer ships.
 *
 *   bun scripts/pack-extension.mjs [--expect-version 1.2.3] [extension/dist] [release-assets/obskure-extension.zip]
 *
 * --expect-version fails unless the built manifest carries that release, so
 * the zip and the installer can never ship a stale extension.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { extensionVersion } from "./lib/version.mjs";
import { zipFolder } from "./lib/zip.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const ZIP_NAME = "obskure-extension.zip";

export function checkManifest(manifest, expected) {
  if (manifest.manifest_version !== 3) throw new Error("extension manifest is not Manifest V3");
  if (expected === undefined) return;
  if (manifest.version_name !== expected || manifest.version !== extensionVersion(expected)) {
    throw new Error(`extension manifest is ${manifest.version_name ?? manifest.version}, expected ${expected}`);
  }
}

export function packExtension(dist, out, expected) {
  const manifestPath = path.join(dist, "manifest.json");
  if (!existsSync(manifestPath)) throw new Error(`${dist} has no manifest.json; build the extension first`);
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  checkManifest(manifest, expected);
  mkdirSync(path.dirname(out), { recursive: true });
  writeFileSync(out, zipFolder(dist));
  return { out, version: manifest.version_name ?? manifest.version };
}

export function parseArgs(argv) {
  const rest = [];
  let expected;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === "--expect-version") {
      expected = argv[++i];
      if (!expected) throw new Error("--expect-version needs a value");
    } else if (argv[i].startsWith("--")) throw new Error(`unknown argument: ${argv[i]}`);
    else rest.push(argv[i]);
  }
  if (rest.length > 2) throw new Error("too many arguments");
  return {
    expected,
    dist: path.resolve(rest[0] ?? path.join(ROOT, "extension", "dist")),
    out: path.resolve(rest[1] ?? path.join(ROOT, "release-assets", ZIP_NAME)),
  };
}

if (import.meta.main) {
  try {
    const { dist, out, expected } = parseArgs(process.argv.slice(2));
    const { version } = packExtension(dist, out, expected);
    console.log(`packed extension ${version} into ${out}`);
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
