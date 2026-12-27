/**
 * Fails when networking shows up where Obskure promises there is none.
 *
 *   bun scripts/guard.mjs [--rust] [--web] [--require-dist]
 *
 * --rust  networking crates in the Windows dependency tree of the app and host
 * --web   fetch, XMLHttpRequest, WebSocket and friends, or a remote URL load,
 *         in UI and extension sources and in their built output
 * Without flags both run. --require-dist also fails when app/dist or
 * extension/dist is missing, so CI cannot pass by skipping them.
 */
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const WINDOWS_TARGET = "x86_64-pc-windows-msvc";
export const SHIPPED_CRATES = ["obskure", "obskure-host"];

/** Crates whose job is talking over a network: HTTP, TLS, WebSocket, DNS, telemetry. */
export const NETWORK_CRATES = new Set([
  "reqwest", "ureq", "hyper", "hyper-util", "hyper-rustls", "hyper-tls", "h2", "h3", "h3-quinn",
  "quinn", "quinn-proto", "isahc", "curl", "curl-sys", "attohttpc", "surf", "minreq", "ehttp",
  "tungstenite", "tokio-tungstenite", "async-tungstenite", "websocket", "ws", "native-tls",
  "tokio-native-tls", "schannel", "rustls", "tokio-rustls", "rustls-native-certs",
  "rustls-platform-verifier", "webpki-roots", "openssl", "openssl-sys", "tiny_http", "tiny-http",
  "actix-web", "axum", "warp", "tide", "rocket", "poem", "salvo", "rouille", "trust-dns-resolver",
  "trust-dns-proto", "hickory-resolver", "hickory-proto", "libp2p", "tonic", "grpcio", "lettre",
  "ssh2", "libssh2-sys", "suppaftp", "rumqttc", "paho-mqtt", "zmq", "sentry", "posthog-rs",
  "opentelemetry-otlp", "tauri-plugin-http", "tauri-plugin-updater", "tauri-plugin-websocket",
  "tauri-plugin-upload", "tauri-plugin-localhost",
]);

/** `cargo tree --prefix none -f {p}` lines to crate names. */
export function crateNames(treeOutput) {
  return [
    ...new Set(
      treeOutput
        .split(/\r?\n/)
        .map((line) => line.trim().split(/\s+/)[0])
        .filter(Boolean),
    ),
  ].sort();
}

export function networkCrates(names) {
  return names.filter((name) => NETWORK_CRATES.has(name));
}

export function checkRust(root = ROOT) {
  const args = ["tree", "--locked", "--target", WINDOWS_TARGET, "--prefix", "none", "-f", "{p}"];
  for (const crate of SHIPPED_CRATES) args.push("-p", crate);
  const result = spawnSync("cargo", args, { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (result.status !== 0) throw new Error(`cargo tree failed\n${result.stderr}`);
  const names = crateNames(result.stdout);
  if (names.length < SHIPPED_CRATES.length) throw new Error("cargo tree returned no crates");
  return networkCrates(names).map((name) => `crate ${name} in the Windows dependency tree`);
}

const URL_START = String.raw`["'\x60]?\s*(?:https?:|wss?:|ftp:)?\/\/`;

/** Each rule: what it catches and the pattern. Kept narrow so a hit is a real finding. */
export const WEB_RULES = [
  ["fetch", /(?<![\w$.])fetch\s*\(|\b(?:window|self|globalThis)\s*\.\s*fetch\b/],
  ["XMLHttpRequest", /\bXMLHttpRequest\b/],
  ["WebSocket", /\bWebSocket\b/],
  ["EventSource", /\bEventSource\b/],
  ["sendBeacon", /\bsendBeacon\b/],
  ["WebTransport", /\bWebTransport\b/],
  ["RTCPeerConnection", /\bRTCPeerConnection\b/],
  ["importScripts", /\bimportScripts\s*\(/],
  ["remote src or href", new RegExp(String.raw`\b(?:src|href|srcset|poster|action|data)\s*=\s*\{?\s*${URL_START}`, "i")],
  ["remote url()", new RegExp(String.raw`url\(\s*${URL_START}`, "i")],
  ["remote @import", new RegExp(String.raw`@import\s+(?:url\()?\s*${URL_START}`, "i")],
  ["remote import", new RegExp(String.raw`(?:\bimport\s*\(\s*|\bfrom\s+|^\s*import\s+)["'\x60](?:https?:)?\/\/`, "m")],
  ["remote script or style element", /\.(?:src|href)\s*=\s*["'`](?:https?:)?\/\//],
];

export function scanText(text, file) {
  const findings = [];
  const lines = text.split(/\r?\n/);
  lines.forEach((line, index) => {
    for (const [name, pattern] of WEB_RULES) {
      if (pattern.test(line)) findings.push(`${file}:${index + 1}: ${name}`);
    }
  });
  return findings;
}

const SCANNED = /\.(?:[cm]?[jt]sx?|html?|css|json|svg)$/i;
const SKIPPED_DIRS = new Set(["node_modules", ".git", "target"]);

export function listScannable(dir) {
  if (!existsSync(dir)) return [];
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (!SKIPPED_DIRS.has(entry.name)) out.push(...listScannable(full));
    } else if (entry.isFile() && SCANNED.test(entry.name)) out.push(full);
  }
  return out.sort();
}

export const SOURCE_DIRS = ["app/src", "app/index.html", "packages/ui/src", "extension/src", "extension/public", "extension/manifest.json", "extension/popup.html"];
export const DIST_DIRS = ["app/dist", "extension/dist"];

function filesUnder(root, entries) {
  return entries.flatMap((entry) => {
    const full = path.join(root, entry);
    if (!existsSync(full)) return [];
    if (statSync(full).isDirectory()) return listScannable(full);
    return SCANNED.test(full) ? [full] : [];
  });
}

export function checkWeb(root = ROOT, { requireDist = false } = {}) {
  const findings = [];
  if (requireDist) {
    for (const dir of DIST_DIRS) if (!existsSync(path.join(root, dir))) findings.push(`${dir} is missing: build it before the guard`);
  }
  for (const file of filesUnder(root, [...SOURCE_DIRS, ...DIST_DIRS])) {
    findings.push(...scanText(readFileSync(file, "utf8"), path.relative(root, file).replaceAll("\\", "/")));
  }
  return findings;
}

if (import.meta.main) {
  const argv = process.argv.slice(2);
  const known = new Set(["--rust", "--web", "--require-dist"]);
  const unknown = argv.filter((a) => !known.has(a));
  if (unknown.length) {
    console.error(`unknown argument: ${unknown[0]}`);
    process.exit(1);
  }
  const all = !argv.includes("--rust") && !argv.includes("--web");
  const findings = [];
  try {
    if (all || argv.includes("--rust")) findings.push(...checkRust());
    if (all || argv.includes("--web")) findings.push(...checkWeb(ROOT, { requireDist: argv.includes("--require-dist") }));
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
  if (findings.length) {
    console.error(`Networking found where there must be none:\n  ${findings.join("\n  ")}`);
    process.exit(1);
  }
  console.log("guard: no networking crates or web network calls found");
}
