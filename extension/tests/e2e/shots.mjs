// Screenshots of the popup (on its fake worker) and of the in-page UI on a
// white and a dark page, into .scratch/extension/shots at the repo root.
//   node tests/e2e/shots.mjs
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { EXT_ID, humanClick, launch, openMenuAt, registerHost, shown, sleep, unregisterHost, until } from "./support.mjs";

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
  b = await launch({ extDir: build });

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
    await p.screenshot({ path: join(out, `${name}.png`), clip: { x: 640, y: 0, width: 460, height: 160 } });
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
