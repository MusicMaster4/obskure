// Playwright's Chromium with the extension loaded from the install folder, headless, its
// own profile, and the test pages served by request interception (no sockets).
import { existsSync, readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { chromium } from "playwright";
import { findChromium, PAGES, until } from "../../../../extension/tests/e2e/support.mjs";
import { EXT_ID } from "./install.mjs";

const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css" };

/// Serves extension/tests/pages for *.example and *.test, refuses everything else.
async function servePages(context) {
  await context.route(
    (u) => u.protocol === "http:" || u.protocol === "https:",
    (route) => {
      const url = new URL(route.request().url());
      if (!/\.(example|test)$/.test(url.hostname)) return route.abort("blockedbyclient");
      const file = join(PAGES, url.pathname === "/" ? "plain.html" : url.pathname);
      if (!file.startsWith(PAGES) || !existsSync(file)) return route.fulfill({ status: 404, body: "not found" });
      return route.fulfill({ status: 200, contentType: TYPES[extname(file)] ?? "text/plain", body: readFileSync(file) });
    },
  );
}

const ours = (w) => w.url().startsWith(`chrome-extension://${EXT_ID}/`);

/// `env` reaches obskure-host.exe, which Chromium starts, and the app the host starts.
export async function openChromium({ profile, extension, env }) {
  const context = await chromium.launchPersistentContext(profile, {
    executablePath: findChromium(),
    headless: true,
    viewport: { width: 1000, height: 700 },
    env,
    args: [
      `--disable-extensions-except=${extension}`,
      `--load-extension=${extension}`,
      "--disable-features=DisableLoadExtensionCommandLineSwitch",
      "--no-first-run",
      "--disable-background-networking",
      "--disable-component-update",
      "--disable-sync",
    ],
  });
  context.setDefaultTimeout(8000);
  const started = [];
  context.on("serviceworker", (w) => ours(w) && started.push(w));
  try {
    await servePages(context);
    const first = context.serviceWorkers().find(ours) ?? (await context.waitForEvent("serviceworker", { predicate: ours, timeout: 15_000 }));
    if (!started.includes(first)) started.push(first);
  } catch (error) {
    await context.close().catch(() => {});
    throw error;
  }
  return {
    context,
    /// Every start of the extension's worker since launch, oldest first.
    started,
    worker: () => started.at(-1),
    async open(url) {
      const page = await context.newPage();
      await page.goto(url);
      return page;
    },
    async popup() {
      const page = await context.newPage();
      await page.goto(`chrome-extension://${EXT_ID}/popup.html`);
      return page;
    },
    close: () => context.close(),
  };
}

/// What everyone who loads an unpacked extension has done: Developer mode on. Without
/// it Chromium disables an unpacked extension the moment it reloads itself.
export async function developerMode(context) {
  const page = await context.newPage();
  try {
    await page.goto("chrome://extensions");
    const toggle = page.locator("#devMode");
    if ((await toggle.getAttribute("aria-pressed")) !== "true") await toggle.click();
    await until(
      () => page.evaluate(() => new Promise((r) => chrome.developerPrivate.getProfileConfiguration((c) => r(c.inDeveloperMode)))),
      4000,
      "Developer mode",
    );
  } finally {
    await page.close();
  }
}
