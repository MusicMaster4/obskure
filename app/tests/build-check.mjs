// Builds the app into a temporary folder and checks what would ship:
//   - no trace of the mock or its sample data
//   - no inline script, eval or remote request, under the CSP from tauri.conf.json
//   - fonts are files, never data: URLs (font-src is 'self' only)
// Then loads the build in headless Chromium with that CSP and records every request.
//   node app/tests/build-check.mjs
import { chromium } from "playwright";
import { build } from "vite";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const appDir = fileURLToPath(new URL("..", import.meta.url));
const conf = JSON.parse(readFileSync(join(appDir, "src-tauri", "tauri.conf.json"), "utf8"));
const csp = conf.app.security.csp;
const out = mkdtempSync(join(tmpdir(), "obskure-build-"));
const problems = [];
const fail = (m) => problems.push(m);

try {
  await build({ root: appDir, logLevel: "warn", build: { outDir: out, emptyOutDir: true } });

  const files = [];
  const walk = (dir) => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else files.push(p);
    }
  };
  walk(out);

  const text = files.filter((f) => [".js", ".css", ".html"].includes(extname(f))).map((f) => ({ f, s: readFileSync(f, "utf8") }));
  const all = text.map((t) => t.s).join("\n");

  for (const needle of ["installMock", "MockBackend", "maren", "Okafor", "Brightwater", "latency"]) {
    if (all.toLowerCase().includes(needle.toLowerCase())) fail(`mock leaked into the bundle: "${needle}"`);
  }
  if (files.some((f) => /mock/i.test(f))) fail("a mock chunk was emitted");

  const html = readFileSync(join(out, "index.html"), "utf8");
  for (const m of html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/g)) {
    if (!/\bsrc=/.test(m[1]) || m[2].trim()) fail("inline script in index.html");
  }
  if (/\son[a-z]+=/i.test(html)) fail("inline event handler in index.html");

  for (const { f, s } of text) {
    if (/\beval\(|new Function\(/.test(s)) fail(`eval or new Function in ${f}`);
    if (/url\(\s*["']?data:font|url\(\s*["']?data:application\/font|data:font\/woff/.test(s)) fail(`inlined font in ${f}`);
    if (/url\(\s*["']?https?:/.test(s)) fail(`remote url() in ${f}`);
    if (/\b(fetch|XMLHttpRequest|WebSocket|EventSource|sendBeacon)\b/.test(s) && !/\.(css|html)$/.test(f)) {
      const hits = [...s.matchAll(/\b(fetch|XMLHttpRequest|WebSocket|EventSource|sendBeacon)\b/g)].map((m) => m[1]);
      console.log(`  note: ${[...new Set(hits)].join(", ")} named in ${f.slice(out.length)} (checked below that nothing is requested)`);
    }
  }

  const urls = new Set();
  // Literal addresses only; "https://" followed by a variable is URL parsing, covered by the request log below.
  for (const m of all.matchAll(/\bhttps?:\/\/[a-z0-9-]+(\.[a-z0-9-]+)+[^\s"'`)<>\\]*/gi)) urls.add(m[0]);
  const harmless = [/^http:\/\/www\.w3\.org\//, /^https:\/\/react\.dev\/errors\//, /^http:\/\/ipc\.localhost/, /^https?:\/\/tauri\.localhost/];
  for (const u of urls) if (!harmless.some((r) => r.test(u))) fail(`unexpected URL in the bundle: ${u}`);
  console.log(`  URLs in the bundle (strings, not requests): ${[...urls].join(" ") || "none"}`);

  const fonts = files.filter((f) => f.endsWith(".woff2"));
  if (fonts.length < 6) fail(`expected 6 font files, found ${fonts.length}`);
  const js = files.filter((f) => f.endsWith(".js")).reduce((n, f) => n + statSync(f).size, 0);
  console.log(`  ${files.length} files, ${(js / 1024).toFixed(0)} KiB of JavaScript, ${fonts.length} fonts`);

  // Load it under the real CSP and watch the network.
  const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2" };
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    const file = join(out, path === "/" ? "index.html" : path);
    try {
      const body = readFileSync(file);
      res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream", "content-security-policy": csp });
      res.end(body);
    } catch {
      res.writeHead(404);
      res.end();
    }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const origin = `http://127.0.0.1:${server.address().port}`;
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1080, height: 720 } });
  const requests = [];
  const violations = [];
  page.on("request", (r) => requests.push(r.url()));
  // A stand-in for the Tauri bridge, so the lock screen renders as it would in the app.
  await page.addInitScript(() => {
    let next = 1;
    window.isTauri = true;
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
      transformCallback: () => next++,
      unregisterCallback: () => {},
      invoke: async (cmd) => {
        if (cmd === "get_state") return { phase: "locked", version: "0.1.0", channel: "stable", sealedBy: "tpm", lockAt: null, lockSeconds: 600, retryAt: null, needsRecovery: false, saveFailed: false, lockedByGuard: false };
        if (cmd === "plugin:event|listen") return next++;
        if (cmd === "plugin:window|is_maximized") return false;
        return null;
      },
    };
  });
  // What the first content holds, before anything is painted: every lock builds a new window.
  await page.addInitScript(() => {
    new MutationObserver((_, observer) => {
      const root = document.getElementById("root");
      if (!root?.firstChild) return;
      observer.disconnect();
      const input = document.querySelector("input[aria-label='Master password']");
      const form = document.querySelector(".gate-form");
      window.__first = { gate: !!document.querySelector(".gate"), focused: !!input && document.activeElement === input, animation: form ? getComputedStyle(form).animationName : null };
    }).observe(document, { childList: true, subtree: true });
  });
  page.on("console", (m) => /Content Security Policy|Refused to/i.test(m.text()) && violations.push(m.text()));
  await page.goto(origin);
  await page.waitForSelector("input[aria-label='Master password']", { timeout: 5000 }).catch(() => fail("the lock screen did not render"));
  const moonPainted = await page.evaluate(() => {
    const c = document.querySelector("canvas.ob-moon");
    return !!c && c.getContext("2d").getImageData(0, 0, c.width, c.height).data.some((v, i) => i % 4 === 3 && v > 0);
  });
  if (!moonPainted) fail("the moon did not paint under the CSP");
  const first = await page.evaluate(() => window.__first);
  if (!first?.gate) fail("the first content was not the lock screen");
  else if (!first.focused) fail("the password field had no focus in the first frame");
  else if (first.animation !== "none") fail(`the lock screen animates in on first paint: ${first.animation}`);
  else console.log("  first frame: lock screen, focused, still");
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(500);
  const loadedFonts = await page.evaluate(() => [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family));
  await browser.close();
  server.close();

  for (const r of requests) if (!r.startsWith(origin) && !r.startsWith("data:")) fail(`remote request: ${r}`);
  for (const v of violations) fail(`CSP: ${v}`);
  if (!loadedFonts.length) fail("no font loaded under the CSP");
  console.log(`  ${requests.length} requests, all to the app origin; fonts loaded: ${[...new Set(loadedFonts)].join(", ")}`);
} finally {
  rmSync(out, { recursive: true, force: true });
}

if (problems.length) {
  console.log(`\nFAIL\n  ${problems.join("\n  ")}`);
  process.exit(1);
}
console.log("\nok: production build is clean");
