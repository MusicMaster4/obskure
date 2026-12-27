// Builds the unpacked extension into extension/dist.
//   bun scripts/build.mjs             production build
//   bun scripts/build.mjs --preview   also builds preview.html, the popup on a fake worker
//   bun scripts/build.mjs --watch     rebuilds on change
//   bun scripts/build.mjs --out=DIR   builds somewhere else, for previews and tests
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { build } from "vite";
import { manifestVersion } from "../src/shared/version.ts";
import { iconFiles } from "./icons.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outArg = process.argv.find((a) => a.startsWith("--out="));
const dist = outArg ? resolve(outArg.slice("--out=".length)) : join(root, "dist");
const args = new Set(process.argv.slice(2));
const preview = args.has("--preview");
const watch = args.has("--watch");

export const CSP = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self'",
  "img-src 'self'",
  "font-src 'self'",
  "connect-src 'none'",
  "object-src 'none'",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
].join("; ");

/** The manifest key and extension id live in docs/IDS.md; the id must follow from the key. */
function identity() {
  const ids = readFileSync(join(root, "..", "docs", "IDS.md"), "utf8");
  const key = /\|\s*Extension manifest `key`\s*\|\s*`([A-Za-z0-9+/=]+)`\s*\|/.exec(ids)?.[1];
  const id = /\|\s*Extension id\s*\|\s*`([a-p]{32})`\s*\|/.exec(ids)?.[1];
  if (!key || !id) throw new Error("docs/IDS.md: extension key or id not found");
  const derived = [...createHash("sha256").update(Buffer.from(key, "base64")).digest("hex").slice(0, 32)]
    .map((c) => String.fromCharCode(97 + parseInt(c, 16)))
    .join("");
  if (derived !== id) throw new Error(`docs/IDS.md: key gives id ${derived}, table says ${id}`);
  return { key, id };
}

function manifest() {
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  const { version, versionName } = manifestVersion(pkg.version);
  const { key, id } = identity();
  const icons = (phase, sizes) => Object.fromEntries(sizes.map((s) => [s, `icons/${phase}-${s}.png`]));
  return {
    manifest_version: 3,
    name: "Obskure",
    description: "Fills logins from the Obskure app on this computer.",
    version,
    version_name: versionName,
    key,
    minimum_chrome_version: "120",
    icons: icons("full", [16, 32, 48, 128]),
    action: { default_title: "Obskure", default_popup: "popup.html", default_icon: icons("new", [16, 32]) },
    background: { service_worker: "background.js", type: "module" },
    content_scripts: [
      {
        matches: ["https://*/*", "http://*/*"],
        js: ["content.js"],
        all_frames: true,
        run_at: "document_idle",
      },
    ],
    commands: {
      fill: { suggested_key: { default: "Alt+L" }, description: "Fill a login, or sign up with a strong password" },
    },
    permissions: ["nativeMessaging", "storage", "alarms"],
    content_security_policy: { extension_pages: CSP },
    // Only ourselves, so nobody: without this any extension could connect, and Chrome warns about an empty list.
    externally_connectable: { ids: [id] },
  };
}

const common = {
  configFile: false,
  logLevel: "warn",
  publicDir: false,
  build: {
    outDir: dist,
    emptyOutDir: false,
    // Readable output for review: no minification, no mangling.
    minify: false,
    sourcemap: false,
    target: "chrome120",
    modulePreload: false,
    reportCompressedSize: false,
    watch: watch ? {} : null,
  },
};

function scriptBuild(entry, file, format) {
  return build({
    ...common,
    root,
    build: {
      ...common.build,
      lib: { entry: join(root, entry), formats: [format], fileName: () => file, name: "obskure" },
    },
  });
}

function popupBuild() {
  const pages = { popup: join(root, "src/popup/popup.html") };
  if (preview) pages.preview = join(root, "src/popup/preview.html");
  return build({
    ...common,
    root: join(root, "src/popup"),
    base: "./",
    plugins: [react()],
    build: {
      ...common.build,
      assetsInlineLimit: 0,
      rollupOptions: { input: pages, output: { entryFileNames: "assets/[name].js", chunkFileNames: "assets/[name].js", assetFileNames: "assets/[name][extname]" } },
    },
  });
}

function writeStatic() {
  mkdirSync(join(dist, "icons"), { recursive: true });
  for (const [name, bytes] of Object.entries(iconFiles())) writeFileSync(join(dist, name), bytes);
  writeFileSync(join(dist, "manifest.json"), `${JSON.stringify(manifest(), null, 2)}\n`);
}

// The folder is wiped first, so only ever a previous build or an empty folder.
if (existsSync(dist) && readdirSync(dist).length && !existsSync(join(dist, "manifest.json"))) {
  throw new Error(`${dist} is not empty and holds no build; not wiping it`);
}
rmSync(dist, { recursive: true, force: true });
mkdirSync(dist, { recursive: true });
writeStatic();
await scriptBuild("src/background/index.ts", "background.js", "es");
await scriptBuild("src/content/index.ts", "content.js", "iife");
await popupBuild();
if (!watch) console.log(`Built ${manifest().version_name} into ${dist}${preview ? " with preview" : ""}`);
