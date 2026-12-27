// Screenshots of the popup (on its fake worker) and of the in-page UI on
// white and dark pages, wide and narrow, into .scratch/extension/shots.
//   node tests/e2e/shots.mjs
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { EXT_ID, humanClick, launch, openMenuAt, registerHost, rowsOn, savedOn, shown, signupBarOn, sleep, unregisterHost, until } from "./support.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const out = resolve(root, "../.scratch/extension/shots");
mkdirSync(out, { recursive: true });

const build = mkdtempSync(join(tmpdir(), "obskure-e2e-shots-"));
const bun = process.platform === "win32" ? "bun.exe" : "bun";
const r = spawnSync(bun, ["scripts/build.mjs", "--preview", `--out=${build}`], { cwd: root, stdio: "inherit" });
if (r.status !== 0) process.exit(1);

const POPUP = [
  ["popup-site", "state=site"],
  ["popup-search", "state=site&q=git"],
  ["popup-empty", "state=empty"],
  ["popup-blank", "state=blank"],
  ["popup-generator", "state=site&view=generator"],
  ["popup-locked", "state=locked"],
  ["popup-unpaired", "state=unpaired"],
  ["popup-denied", "state=denied"],
  ["popup-pairing", "state=pairing"],
  ["popup-missing", "state=missing"],
  ["popup-offline", "state=offline"],
  ["popup-connecting", "state=connecting"],
];

const DARK = "body { background: #0d1117; color: #e6edf3; } form, .card { background: #161b22; border-color: #30363d; } label { color: #9da7b3; } input { background: #0d1117; border-color: #30363d; color: #e6edf3; } button { background: #238636; }";
const SIGNUP_DARK =
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Create account</title><link rel="stylesheet" href="/style.css"><style>${DARK}</style></head><body>` +
  '<form action="/welcome-dark.html" method="post"><h1>Create your account</h1><label for="email">Email</label><input id="email" name="email" type="email">' +
  '<label for="pw">Password</label><input id="pw" name="password" type="password" autocomplete="new-password">' +
  '<label for="pw2">Confirm password</label><input id="pw2" name="password2" type="password" autocomplete="new-password"><button type="submit">Sign up</button></form></body></html>';

const WIDE = { width: 1100, height: 760 };
const NARROW = { width: 380, height: 700 };
/** The bar's corner: the top right, or all of a narrow window's top. */
const corner = (v) => (v.width > 600 ? { x: v.width - 460, y: 0, width: 460, height: 120 } : { x: 0, y: 0, width: v.width, height: 120 });

async function shotMenu(b, url, selector, name, { clip } = {}) {
  const page = await b.context.newPage();
  await page.goto(url);
  await openMenuAt(page, selector);
  await sleep(500);
  await page.screenshot({ path: join(out, `${name}.png`), clip });
  return page;
}

let hostDir = null;
let b = null;
try {
  hostDir = registerHost();
  b = await launch({
    extDir: build,
    config: { defaultEmail: "jubarte.moon@proton.me", emails: ["me@work.example", "old.address@mail.example"] },
    extraPages: { "/signup-dark.html": SIGNUP_DARK },
  });

  const popup = await b.context.newPage();
  await popup.setViewportSize({ width: 372, height: 520 });
  for (const [name, query] of POPUP) {
    await popup.goto(`chrome-extension://${EXT_ID}/preview.html?${query}`);
    await sleep(name === "popup-search" ? 900 : 700);
    await popup.screenshot({ path: join(out, `${name}.png`) });
  }

  const area = { x: 330, y: 150, width: 440, height: 520 };
  await shotMenu(b, "https://login.example/plain.html", "#user", "page-white-menu", { clip: area });
  await shotMenu(b, "https://login.example/dark.html", "#user", "page-dark-menu", { clip: area });
  await shotMenu(b, "https://login.example/signup.html", "#s1", "page-white-generate", { clip: { x: 330, y: 200, width: 440, height: 560 } });
  await shotMenu(b, "https://login.example/otp-boxes.html", "input >> nth=5", "page-white-otp", { clip: area });
  const moons = await b.context.newPage();
  await moons.goto("https://login.example/dark.html");
  await until(async () => (await shown(moons, "moon")).length === 2, 6000, "moons");
  await moons.screenshot({ path: join(out, "page-dark-moons.png"), clip: area });

  // Chrome leaves the suggested key unassigned for an unpacked extension; assign it so the bar shows it.
  const ext = await b.context.newPage();
  await ext.goto("chrome://extensions/shortcuts");
  await ext.evaluate(
    (id) => new Promise((res) => chrome.developerPrivate.updateExtensionCommand({ extensionId: id, commandName: "fill", keybinding: "Ctrl+Shift+L" }, res)),
    EXT_ID,
  );
  await ext.close();

  // Each shot on its own site: the default email bar shows three times per site.
  let site = 0;
  const signupPages = [
    ["white", "sites/amazon-register.html"],
    ["dark", "signup-dark.html"],
  ];
  for (const [tone, path] of signupPages) {
    for (const [size, viewport] of [
      ["wide", WIDE],
      ["narrow", NARROW],
    ]) {
      const p = await b.context.newPage();
      await p.setViewportSize(viewport);
      await p.goto(`https://shot${(site += 1)}.test/${path}`);
      await signupBarOn(p);
      await sleep(500);
      await p.screenshot({ path: join(out, `page-${tone}-signup-${size}.png`), clip: corner(viewport) });
      if (size === "narrow") await p.screenshot({ path: join(out, `page-${tone}-signup-narrow-full.png`) });
      await p.close();
    }
    // A typed address, and the strong password offered under it.
    const p = await b.context.newPage();
    await p.goto(`https://shot${(site += 1)}.test/${path}`);
    const email = tone === "white" ? "#ap_email" : "#email";
    await p.click(email);
    await rowsOn(p);
    await sleep(400);
    await p.screenshot({ path: join(out, `page-${tone}-addresses.png`), clip: { x: 330, y: 80, width: 440, height: 520 } });
    await p.keyboard.type("jubarte@mail.example");
    await rowsOn(p);
    await sleep(500);
    await p.screenshot({ path: join(out, `page-${tone}-offer.png`), clip: { x: 330, y: 80, width: 440, height: 520 } });
    await p.close();
  }

  for (const [page, next, tone] of [
    ["plain.html", "welcome.html", "white"],
    ["dark.html", "welcome-dark.html", "dark"],
  ]) {
    for (const [size, viewport] of [
      ["wide", WIDE],
      ["narrow", NARROW],
    ]) {
      const p = await b.context.newPage();
      await p.setViewportSize(viewport);
      await p.goto(`https://shot${(site += 1)}.test/${page}`);
      await p.fill("#user", "new@mail.example");
      await p.fill("#pass", "n3w-Pass!word");
      await Promise.all([p.waitForURL(`**/${next}`), p.click("button[type=submit]")]);
      await savedOn(p);
      await sleep(400);
      await p.screenshot({ path: join(out, `page-${tone}-saved-${size}.png`), clip: corner(viewport) });
      await p.close();
    }
  }

  b.setConfig({ autoSave: false });
  for (const [page, next, name] of [
    ["plain.html", "welcome.html", "page-white-bar"],
    ["dark.html", "welcome-dark.html", "page-dark-bar"],
  ]) {
    const p = await b.context.newPage();
    await p.goto(`https://login.example/${page}`);
    await p.fill("#user", "new@mail.example");
    await p.fill("#pass", "n3w-Pass!word");
    await Promise.all([p.waitForURL(`**/${next}`), p.click("button[type=submit]")]);
    await until(async () => (await shown(p, "bar")).some((x) => x.text.includes("?")), 8000, "bar");
    await sleep(500);
    await p.screenshot({ path: join(out, `${name}.png`), clip: corner(WIDE) });
    const save = (await shown(p, "btn")).find((x) => x.text === "Save");
    await humanClick(p, save.box);
  }

  b.setConfig({ locked: true });
  await sleep(400);
  await shotMenu(b, "https://login.example/dark.html", "#user", "page-dark-locked", { clip: area });
  console.log(`Screenshots in ${out}`);
} finally {
  await b?.close();
  unregisterHost(hostDir);
  rmSync(build, { recursive: true, force: true });
}
