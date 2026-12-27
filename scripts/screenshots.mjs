// Regenerates docs/images: the banner, the app's browser preview (mock backend) and the popup preview.
//   node scripts/screenshots.mjs [name ...]
// Both Vite servers listen on free localhost ports and keep their caches in a temp folder,
// so a running `tauri dev` and the shared extension/dist are left alone.
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { chromium } from "playwright";
import { createServer } from "vite";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const OUT = join(ROOT, "docs", "images");

const APP = { width: 1080, height: 720 };
const POPUP = { width: 372, height: 520 };
const BANNER = { width: 1280, height: 320 };

export const SHOTS = [
  { name: "banner", server: "app", path: "/__banner", size: BANNER },
  { name: "app-locked", server: "app", path: "/?phase=locked", size: APP },
  { name: "app-vault", server: "app", path: "/?phase=unlocked&screen=vault&item=github", size: APP },
  { name: "app-generator", server: "app", path: "/?phase=unlocked&screen=generator", size: APP },
  { name: "app-health", server: "app", path: "/?phase=unlocked&screen=health", size: APP },
  { name: "app-browser", server: "app", path: "/?phase=unlocked&screen=settings&section=browser", size: APP },
  { name: "popup-site", server: "popup", path: "/preview.html?state=site", size: POPUP },
  { name: "popup-locked", server: "popup", path: "/preview.html?state=locked", size: POPUP },
];

const BANNER_MODULE = "\0obskure-banner";

const BANNER_HTML = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <script type="module" src="/@id/__x00__obskure-banner"></script>
    <style>
      html, body { margin: 0; width: ${BANNER.width}px; height: ${BANNER.height}px; background: var(--night); }
      main { display: flex; align-items: center; justify-content: center; gap: 56px; height: 100%; }
      canvas { width: 192px; height: 192px; image-rendering: pixelated; }
      h1 { margin: 0; font: 400 104px/1 var(--display); color: var(--bone); letter-spacing: -0.01em; }
      p { margin: 14px 0 0 4px; font: 400 23px/1.3 var(--sans); color: var(--ash); }
    </style>
  </head>
  <body>
    <main>
      <canvas width="48" height="48"></canvas>
      <div><h1>obskure</h1><p>Offline password manager for Windows</p></div>
    </main>
  </body>
</html>
`;

const BANNER_SOURCE = `
import "@obskure/ui/fonts.css";
import "@obskure/ui/tokens.css";
import { drawMoon } from "@obskure/ui/moon";

const css = getComputedStyle(document.documentElement);
const color = (name) => css.getPropertyValue(name).trim();
drawMoon(document.querySelector("canvas").getContext("2d"), {
  phase: 0.74,
  cells: 48,
  light: color("--light"),
  shade: color("--shelf"),
});
`;

/** Serves the banner page from memory so it needs no file in the app. */
function bannerPlugin() {
  return {
    name: "obskure-banner",
    load: (id) => (id === BANNER_MODULE ? BANNER_SOURCE : null),
    configureServer(server) {
      server.middlewares.use("/__banner", (_req, res) => {
        res.setHeader("content-type", "text/html");
        res.end(BANNER_HTML);
      });
    },
  };
}

async function startServer(config) {
  const server = await createServer({
    clearScreen: false,
    logLevel: "error",
    ...config,
    server: { host: "localhost", port: 0, strictPort: false, hmr: false },
  });
  await server.listen();
  const { port } = server.httpServer.address();
  return { server, url: `http://localhost:${port}` };
}

function startApp(cacheDir) {
  const root = join(ROOT, "app");
  return startServer({ root, configFile: join(root, "vite.config.ts"), cacheDir, plugins: [bannerPlugin()] });
}

function startPopup(cacheDir) {
  return startServer({ root: join(ROOT, "extension", "src", "popup"), configFile: false, cacheDir, plugins: [react()] });
}

async function capture(browser, base, shot) {
  const page = await browser.newPage({
    viewport: shot.size,
    deviceScaleFactor: 2,
    colorScheme: "dark",
    reducedMotion: "reduce",
  });
  try {
    await page.goto(base + shot.path, { waitUntil: "networkidle" });
    await page.evaluate(() => document.fonts.ready);
    // The mock answers after a tick and a few things fade in; let them settle.
    await page.waitForTimeout(900);
    const file = join(OUT, `${shot.name}.png`);
    await page.screenshot({ path: file });
    return file;
  } finally {
    await page.close();
  }
}

export function pickShots(names) {
  if (names.length === 0) return SHOTS;
  const unknown = names.filter((n) => !SHOTS.some((s) => s.name === n));
  if (unknown.length) throw new Error(`unknown shot: ${unknown.join(", ")}`);
  return SHOTS.filter((s) => names.includes(s.name));
}

export async function main(names) {
  // Vite's dependency optimizer (rolldown) fails inside Bun and the pages then never load.
  if (process.versions.bun) throw new Error("run this with node: node scripts/screenshots.mjs");
  const shots = pickShots(names);
  mkdirSync(OUT, { recursive: true });
  const cache = mkdtempSync(join(tmpdir(), "obskure-shots-"));
  const servers = {};
  let browser;
  try {
    const needs = new Set(shots.map((s) => s.server));
    const [app, popup, chrome] = await Promise.all([
      needs.has("app") ? startApp(join(cache, "app")) : null,
      needs.has("popup") ? startPopup(join(cache, "popup")) : null,
      chromium.launch(),
    ]);
    Object.assign(servers, { app, popup });
    browser = chrome;
    const files = await Promise.all(shots.map((s) => capture(browser, servers[s.server].url, s)));
    for (const f of files) console.log(`wrote ${f}`);
  } finally {
    await browser?.close();
    await Promise.all(Object.values(servers).map((s) => s?.server.close()));
    rmSync(cache, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  await main(process.argv.slice(2));
}
