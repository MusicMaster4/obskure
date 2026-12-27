// Shared pieces for the end-to-end tests: the bundled Chromium, the fake
// native host, test pages served by request interception (no sockets), and a
// way to see into our closed shadow root through the DevTools protocol.
import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const here = dirname(fileURLToPath(import.meta.url));
export const EXT_DIR = resolve(here, "../../dist");
export const PAGES = resolve(here, "../pages");
export const EXT_ID = "hjeamaeppfbienbpfalmjlajogcadadp";
export const HOST_NAME = "com.obskure.host";
/**
 * Chromium and Chrome for Testing builds read this key; Google Chrome reads
 * Software\Google\Chrome instead, so the user's own browser never sees it.
 */
export const REG_KEY = `HKCU\\Software\\Chromium\\NativeMessagingHosts\\${HOST_NAME}`;
const MARK = "obskure-e2e-";

export function findChromium() {
  const root = join(process.env.LOCALAPPDATA ?? "", "ms-playwright");
  const dirs = existsSync(root) ? readdirSync(root).filter((d) => /^chromium-\d+$/.test(d)) : [];
  dirs.sort((a, b) => Number(b.split("-")[1]) - Number(a.split("-")[1]));
  for (const d of dirs) {
    const exe = join(root, d, "chrome-win64", "chrome.exe");
    if (existsSync(exe)) return exe;
  }
  throw new Error(`No Playwright Chromium in ${root}`);
}

function regValue() {
  try {
    const out = execFileSync("reg", ["query", REG_KEY, "/ve"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
    return /REG_SZ\s+(.+)\s*$/m.exec(out)?.[1]?.trim() ?? "";
  } catch {
    return null;
  }
}

/** Writes the host manifest and registers it. Refuses to replace a key that is not ours. */
export function registerHost() {
  const existing = regValue();
  if (existing !== null && !existing.includes(MARK)) {
    throw new Error(`${REG_KEY} already exists and points to ${existing}; not touching it`);
  }
  // app/tests/e2e uses the same key; a manifest that still exists belongs to a live run.
  if (existing && existsSync(existing)) throw new Error(`another test run owns ${REG_KEY} (${existing})`);
  const dir = mkdtempSync(join(tmpdir(), `${MARK}host-`));
  const cmd = join(dir, "host.cmd");
  writeFileSync(cmd, `@echo off\r\n"${process.execPath}" "${join(here, "fake-host.mjs")}" %*\r\n`);
  const manifest = join(dir, `${HOST_NAME}.json`);
  writeFileSync(
    manifest,
    JSON.stringify({ name: HOST_NAME, description: "Obskure test host", path: cmd, type: "stdio", allowed_origins: [`chrome-extension://${EXT_ID}/`] }, null, 2),
  );
  execFileSync("reg", ["add", REG_KEY, "/ve", "/t", "REG_SZ", "/d", manifest, "/f"], { stdio: "ignore" });
  return dir;
}

export function unregisterHost(dir) {
  const existing = regValue();
  if (dir && existing?.startsWith(dir)) execFileSync("reg", ["delete", REG_KEY, "/f"], { stdio: "ignore" });
  if (dir) rmSync(dir, { recursive: true, force: true });
}

export const hostRegistered = () => {
  const v = regValue();
  return v !== null && v.includes(MARK);
};

const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".json": "application/json" };

/**
 * Serves tests/pages for every *.example and *.test address and refuses
 * everything else. `headers` adds response headers by path.
 */
async function routePages(context, extra, headers) {
  const web = (u) => u.protocol === "http:" || u.protocol === "https:";
  await context.route(web, async (route) => {
    const url = new URL(route.request().url());
    if (!/\.(example|test)$/.test(url.hostname) && url.hostname !== "localhost") return route.abort("blockedbyclient");
    const name = url.pathname === "/" ? "/plain.html" : url.pathname;
    const head = headers[name] ?? {};
    const fromExtra = extra[name] ?? (name === "/react-app.js" && process.env.OBSKURE_E2E_REACT ? readFileSync(process.env.OBSKURE_E2E_REACT) : undefined);
    if (fromExtra) return route.fulfill({ status: 200, contentType: TYPES[extname(name)] ?? "text/plain", headers: head, body: fromExtra });
    const file = join(PAGES, name);
    if (!file.startsWith(PAGES) || !existsSync(file)) return route.fulfill({ status: 404, body: "not found" });
    return route.fulfill({ status: 200, contentType: TYPES[extname(name)] ?? "text/plain", headers: head, body: readFileSync(file) });
  });
}

export const ITEMS = {
  github: { id: "gh1", title: "GitHub", username: "jubarte", password: "s3cret-GH!pass", urls: ["https://login.example"], otp: "482913" },
  work: { id: "gh2", title: "GitHub work", username: "me@work.example", password: "w0rk-Pass#22", urls: ["https://login.example"] },
  frame: { id: "fr1", title: "Frame login", username: "frameuser", password: "fr4me-PW", urls: ["https://auth.test"] },
  plainHttp: { id: "ht1", title: "Old site", username: "olduser", password: "old-pw-1", urls: ["http://legacy.example"] },
};

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function until(fn, ms = 8000, what = "condition") {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    try {
      last = await fn();
      if (last) return last;
    } catch (e) {
      last = e;
    }
    await sleep(50);
  }
  throw new Error(`Timed out waiting for ${what}${last instanceof Error ? `: ${last.message}` : ""}`);
}

/**
 * One browser with the extension, its own profile and its own fake app.
 * `paired` seeds a pairing on both sides so tests start in a session.
 */
export async function launch({
  config = {},
  paired = true,
  extraPages = {},
  headers = {},
  extDir = EXT_DIR,
  viewport = { width: 1100, height: 760 },
  scale = 1,
  ignoreDefaultArgs = [],
} = {}) {
  if (!hostRegistered()) throw new Error("Run through tests/e2e/run.mjs, which registers the fake host");
  const dir = mkdtempSync(join(tmpdir(), `${MARK}run-`));
  const profile = join(dir, "profile");
  const fake = join(dir, "fake");
  mkdirSync(fake, { recursive: true });
  const cfg = { locked: false, disk: "0.1.0", autofill: true, allow: "allow", items: [ITEMS.github, ITEMS.work, ITEMS.frame], ...config };
  writeFileSync(join(fake, "config.json"), JSON.stringify(cfg));
  const key = Buffer.alloc(32, 9).toString("base64");
  const pairId = "0011223344556677";
  if (paired) writeFileSync(join(fake, "pairings.json"), JSON.stringify({ [pairId]: key }));

  const context = await chromium.launchPersistentContext(profile, {
    executablePath: findChromium(),
    headless: true,
    viewport,
    deviceScaleFactor: scale,
    ignoreDefaultArgs,
    env: { ...process.env, OBSKURE_FAKE_DIR: fake },
    args: [
      `--disable-extensions-except=${extDir}`,
      `--load-extension=${extDir}`,
      "--disable-features=DisableLoadExtensionCommandLineSwitch",
      "--no-first-run",
      "--disable-background-networking",
      "--disable-component-update",
      "--disable-sync",
    ],
  });
  context.setDefaultTimeout(8000);
  let sw;
  try {
    await routePages(context, extraPages, headers);
    sw = context.serviceWorkers().find((w) => w.url().startsWith(`chrome-extension://${EXT_ID}/`));
    sw ??= await context.waitForEvent("serviceworker", { timeout: 15000 });
  } catch (e) {
    await context.close().catch(() => undefined);
    throw e;
  }
  const readLog = () => {
    const p = join(fake, "log.jsonl");
    return existsSync(p)
      ? readFileSync(p, "utf8")
          .split("\n")
          .filter(Boolean)
          .flatMap((l) => {
            try {
              return [JSON.parse(l)];
            } catch {
              return [];
            }
          })
      : [];
  };

  const setConfig = (patch) => {
    const now = JSON.parse(readFileSync(join(fake, "config.json"), "utf8"));
    writeFileSync(join(fake, "config.json"), JSON.stringify({ ...now, ...patch }));
  };
  const answered = (t) => readLog().some((e) => e.dir === "out" && e.frame?.t === t);
  try {
    // A fresh profile has no pairing, so the worker's first hello is unpaired.
    await until(() => answered("unpaired"), 15000, "the first hello");
    if (paired) {
      await sw.evaluate(async ([id, k]) => chrome.storage.local.set({ pairing: { id, key: k } }), [pairId, key]);
      // End that first link so the worker reconnects with the pairing id.
      setConfig({ kick: Date.now() });
      await until(() => answered("session"), 15000, "a session");
      // The worker asks for the status once it has the session: from then on it says "ready" to pages.
      await until(() => readLog().some((e) => e.req?.op === "status"), 15000, "the worker to be ready");
    }
  } catch (e) {
    await context.close().catch(() => undefined);
    throw e;
  }

  return {
    context,
    dir,
    fake,
    get sw() {
      return context.serviceWorkers().find((w) => w.url().startsWith(`chrome-extension://${EXT_ID}/`)) ?? sw;
    },
    log: readLog,
    requests: (op) => readLog().filter((e) => e.req && (!op || e.req.op === op)).map((e) => e.req),
    setConfig,
    note: (text) => appendFileSync(join(fake, "log.jsonl"), `${JSON.stringify({ note: text })}\n`),
    async close() {
      await context.close().catch(() => undefined);
      for (let i = 0; i < 20; i += 1) {
        try {
          rmSync(dir, { recursive: true, force: true });
          return;
        } catch {
          await sleep(150);
        }
      }
    },
  };
}

/**
 * Boxes (in page coordinates) and text of elements inside our closed shadow
 * root. Page scripts cannot do this; DevTools can, which is all tests need.
 * `frame` reads a child frame, which for another site is its own process.
 */
export async function shadowElements(page, className, frame = page.mainFrame()) {
  const main = frame === page.mainFrame();
  let offset = { x: 0, y: 0 };
  if (!main) {
    const owner = await frame.frameElement();
    const box = await owner.boundingBox();
    const inner = await owner.evaluate((e) => ({ x: e.clientLeft, y: e.clientTop }));
    offset = { x: box.x + inner.x, y: box.y + inner.y };
  }
  const cdp = await page.context().newCDPSession(main ? page : frame);
  try {
    const { root } = await cdp.send("DOM.getDocument", { depth: -1, pierce: true });
    const found = [];
    // Our UI draws its words as generated content from data-t, so read those too.
    const own = (n) => {
      const a = n.attributes ?? [];
      const i = a.indexOf("data-t");
      return i >= 0 && i % 2 === 0 ? a[i + 1] : "";
    };
    const text = (n) => (n.nodeType === 3 ? n.nodeValue : [own(n), ...(n.children ?? []).map(text)].join(" ")).replace(/\s+/g, " ").trim();
    // Child frames (n.contentDocument) are left out: their boxes are not in page coordinates.
    const walk = (n, inClosed) => {
      const attrs = n.attributes ?? [];
      const cls = attrs[attrs.indexOf("class") + 1];
      if (inClosed && attrs.includes("class") && cls.split(" ").includes(className)) found.push(n);
      for (const c of n.children ?? []) walk(c, inClosed);
      for (const sr of n.shadowRoots ?? []) walk(sr, inClosed || sr.shadowRootType === "closed");
    };
    walk(root, false);
    const out = [];
    for (const n of found) {
      let box = null;
      try {
        const m = await cdp.send("DOM.getBoxModel", { nodeId: n.nodeId });
        const q = m.model.border;
        box = { x: q[0] + offset.x, y: q[1] + offset.y, width: q[2] - q[0], height: q[5] - q[1] };
      } catch {
        box = null;
      }
      out.push({ box, text: text(n) });
    }
    return out;
  } finally {
    await cdp.detach().catch(() => undefined);
  }
}

export const shown = async (page, className, frame) => (await shadowElements(page, className, frame)).filter((e) => e.box && e.box.width > 0);

/** Runs `expression` in our content script's world, which the page cannot reach. */
export async function inOurWorld(page, expression) {
  const cdp = await page.context().newCDPSession(page);
  try {
    const worlds = [];
    cdp.on("Runtime.executionContextCreated", (e) => worlds.push(e.context));
    await cdp.send("Runtime.enable");
    const ours = await until(() => worlds.find((c) => c.auxData?.type === "isolated" && c.origin === `chrome-extension://${EXT_ID}`), 3000, "our content script world");
    const r = await cdp.send("Runtime.evaluate", { contextId: ours.id, awaitPromise: true, returnByValue: true, expression });
    return r.result.value;
  } finally {
    await cdp.detach().catch(() => undefined);
  }
}

/** A person's click: move in, rest, move a little, then click. */
export async function humanClick(page, box, { rest = 650 } = {}) {
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x - 12, y - 4, { steps: 4 });
  await sleep(rest);
  await page.mouse.move(x, y, { steps: 5 });
  await sleep(60);
  await page.mouse.click(x, y);
}

/** The moon inside a field, or beside it for code boxes. */
export async function moonOf(page, selector, frame = page.mainFrame()) {
  const field = frame.locator(selector).first();
  await field.waitFor({ state: "visible" });
  return until(async () => {
    const r = await field.boundingBox();
    const moons = await shown(page, "moon", frame);
    return moons.find((m) => m.box.y >= r.y - 4 && m.box.y + m.box.height <= r.y + r.height + 4 && m.box.x > r.x && m.box.x < r.x + r.width + 40);
  }, 8000, `moon in ${selector}`);
}

/** Clicks the moon in a field and waits for the menu to show rows or a note. */
export async function openMenuAt(page, selector, frame = page.mainFrame()) {
  const moon = await moonOf(page, selector, frame);
  await page.mouse.click(moon.box.x + moon.box.width / 2, moon.box.y + moon.box.height / 2);
  return until(async () => {
    const rows = await shown(page, "row", frame);
    const notes = await shown(page, "note", frame);
    return rows.length || notes.length ? { rows, notes } : null;
  }, 8000, "menu");
}

/** Opens the menu in a field and clicks the row whose text contains `text`. */
export async function pick(page, selector, text, frame = page.mainFrame()) {
  const { rows } = await openMenuAt(page, selector, frame);
  const row = rows.find((r) => r.text.includes(text));
  if (!row) throw new Error(`No row with "${text}" in ${JSON.stringify(rows.map((r) => r.text))}`);
  await humanClick(page, row.box);
}

export const valueOf = (frame, selector) => frame.locator(selector).first().inputValue();

export const waitValue = (frame, selector, want, ms = 6000) =>
  until(async () => (await valueOf(frame, selector)) === want, ms, `${selector} to be filled`);

/** Which of `selectors` have one of our moons on them right now. Fields off screen never do. */
export async function moonsOn(page, selectors, frame = page.mainFrame()) {
  const moons = await shown(page, "moon", frame);
  const out = [];
  for (const sel of selectors) {
    const r = await frame.locator(sel).first().boundingBox();
    if (!r) continue;
    const on = moons.some((m) => m.box.y >= r.y - 4 && m.box.y + m.box.height <= r.y + r.height + 4 && m.box.x > r.x && m.box.x < r.x + r.width + 40);
    if (on) out.push(sel);
  }
  return out;
}

/** The save or update bar, once it shows a question. */
export function barOn(page, ms = 8000) {
  return until(async () => {
    const bars = await shown(page, "bar");
    return bars.length && bars[0].text.includes("?") ? bars[0] : null;
  }, ms, "save bar");
}

/** The bar once it says a login was saved without asking. */
export function savedOn(page, ms = 8000) {
  return until(async () => {
    const bars = await shown(page, "bar");
    return bars.length && /^Saved\b/.test(bars[0].text) ? bars[0] : null;
  }, ms, "Saved bar");
}

/** The button in our UI whose text is exactly `text`. */
export async function button(page, text) {
  return until(async () => (await shown(page, "btn")).find((x) => x.text === text), 6000, `button ${text}`);
}

/** The default email bar, once it shows. */
export function signupBarOn(page, ms = 8000) {
  return until(async () => (await shown(page, "bar")).find((x) => x.text.includes("Use default email")), ms, "default email bar");
}

/** Waits `ms`, then tells whether any bar of ours is drawn. */
export async function barAfter(page, ms = 1500) {
  await sleep(ms);
  return (await shown(page, "bar")).length > 0;
}

export const barGone = (page, ms = 4000) => until(async () => (await shown(page, "bar")).length === 0, ms, "the bar to go away");

/** The rows of our menu, once some show. */
export const rowsOn = (page, ms = 6000, frame = page.mainFrame()) =>
  until(async () => {
    const rows = await shown(page, "row", frame);
    return rows.length ? rows : null;
  }, ms, "menu rows");

/** The tab the shortcut would act on, then the shortcut itself, through the worker's own listener. */
export async function pressShortcut(b, page) {
  await page.bringToFront();
  await b.sw.evaluate(async () => {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    chrome.commands.onCommand.dispatch("fill", tab);
  });
}
