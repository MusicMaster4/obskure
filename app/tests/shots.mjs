// Screenshots of every screen and state against the mock, for review and the README.
//   node app/tests/shots.mjs [filter,filter] [--sizes]    (dev server must be running)
// BASE defaults to http://localhost:1430/. Images go to .scratch/ui.
import { chromium } from "playwright";
import { mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const BASE = process.env.BASE ?? "http://localhost:1430/";
const OUT = fileURLToPath(new URL("../../.scratch/ui/", import.meta.url));
const args = process.argv.slice(2);
const filters = args.find((a) => !a.startsWith("--"))?.split(",") ?? [];
const sizes = args.includes("--sizes")
  ? [
      { tag: "1080", width: 1080, height: 720, dpr: 1 },
      { tag: "820", width: 820, height: 560, dpr: 1 },
      { tag: "125", width: 1080, height: 720, dpr: 1.25 },
      { tag: "2x", width: 1080, height: 720, dpr: 2 },
    ]
  : [{ tag: "1080", width: 1080, height: 720, dpr: 1 }];

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const SCENES = [
  ["welcome", "phase=onboarding", async (p) => wait(900)],
  ["ob-password", "phase=onboarding&step=password", async (p) => {
    await p.getByLabel("Master password", { exact: true }).fill("orbit velvet");
    await wait(400);
  }],
  ["ob-password-strong", "phase=onboarding&step=password", async (p) => {
    await p.getByRole("button", { name: "Suggest one" }).click();
    await wait(400);
  }],
  ["ob-authenticator", "phase=onboarding&step=authenticator", async (p) => wait(500)],
  ["ob-authenticator-key", "phase=onboarding&step=authenticator", async (p) => {
    await p.getByRole("button", { name: /Show key/ }).click();
    await p.getByLabel("Code from the app").fill("000000");
    await wait(700);
  }],
  ["ob-recovery", "phase=onboarding&step=recovery", async (p) => wait(500)],
  ["ob-recovery-check", "phase=onboarding&step=recovery", async (p) => {
    await p.getByRole("button", { name: "I saved it" }).click();
    await wait(500);
  }],
  ["ob-browser", "phase=onboarding&step=browser&latency=0.3", async (p) => {
    await p.getByRole("button", { name: "Open extensions" }).click();
    await p.getByRole("button", { name: "Copy path" }).click();
    await wait(1400);
  }],
  ["ob-import", "phase=onboarding&step=import", async (p) => {
    await p.getByRole("button", { name: "Choose CSV file" }).click();
    await wait(900);
  }],
  ["ob-have-vault", "phase=onboarding", async (p) => {
    await p.getByRole("button", { name: "I have a vault" }).click();
    await wait(500);
  }],
  ["lock", "phase=locked", async (p) => wait(500)],
  ["lock-wrong", "phase=locked&latency=0.2", async (p) => {
    await p.getByLabel("Master password").fill("wrong one");
    await p.keyboard.press("Enter");
    await wait(900);
  }],
  ["lock-throttled", "phase=locked&throttle=42", async (p) => wait(500)],
  ["lock-recovery-needed", "phase=locked&recovery=1", async (p) => wait(500)],
  ["code", "phase=code", async (p) => wait(900)],
  ["code-wrong", "phase=code&latency=0.2", async (p) => {
    await p.getByLabel("Authenticator code").fill("000000");
    await wait(800);
  }],
  ["vault", "phase=unlocked&item=github", async (p) => wait(700)],
  ["vault-revealed", "phase=unlocked&item=github&code=unlock_only", async (p) => {
    await p.getByRole("button", { name: "Show password" }).first().click();
    await wait(700);
  }],
  ["vault-copied", "phase=unlocked&item=netflix&code=unlock_only", async (p) => {
    await p.getByRole("button", { name: "maren.okafor@gmail.com" }).click();
    await wait(2500);
  }],
  ["vault-notes", "phase=unlocked&item=wi-fi-at-home&code=unlock_only", async (p) => {
    await p.getByRole("button", { name: "Show notes" }).first().click();
    await wait(700);
  }],
  ["vault-history", "phase=unlocked&item=github&code=unlock_only", async (p) => {
    await p.getByRole("button", { name: /History/ }).click();
    await wait(500);
  }],
  ["vault-search", "phase=unlocked&q=pa", async (p) => wait(600)],
  ["vault-nomatch", "phase=unlocked&q=zzzz", async (p) => wait(600)],
  ["vault-edit", "phase=unlocked&item=github&edit=1", async (p) => wait(600)],
  ["vault-new", "phase=unlocked&new=1", async (p) => wait(600)],
  ["vault-empty", "phase=unlocked&empty=1", async (p) => wait(700)],
  ["vault-code-prompt", "phase=unlocked&item=github&code=always", async (p) => {
    await p.getByRole("button", { name: "Show password" }).first().click();
    await wait(600);
  }],
  ["vault-deleted-toast", "phase=unlocked&item=spotify", async (p) => {
    await p.getByRole("button", { name: "Delete", exact: true }).click();
    await wait(600);
  }],
  ["vault-update", "phase=unlocked&item=proton&update=available", async (p) => wait(600)],
  ["vault-pairing", "phase=unlocked&item=proton&pairing=1", async (p) => wait(600)],
  ["deleted", "phase=unlocked&screen=deleted", async (p) => wait(600)],
  ["generator", "phase=unlocked&screen=generator", async (p) => wait(600)],
  ["generator-words", "phase=unlocked&screen=generator", async (p) => {
    await p.getByRole("radio", { name: "Words" }).click();
    await wait(500);
  }],
  ["health", "phase=unlocked&screen=health", async (p) => wait(1600)],
  ["settings-security", "phase=unlocked&screen=settings&section=security", async (p) => wait(600)],
  ["settings-master", "phase=unlocked&screen=settings&section=security", async (p) => {
    await p.getByRole("button", { name: "Change" }).click();
    await wait(600);
  }],
  ["settings-browser", "phase=unlocked&screen=settings&section=browser", async (p) => wait(600)],
  ["settings-backup", "phase=unlocked&screen=settings&section=backup", async (p) => wait(600)],
  ["settings-updates", "phase=unlocked&screen=settings&section=updates&update=available", async (p) => wait(600)],
  ["settings-updates-current", "phase=unlocked&screen=settings&section=updates", async (p) => wait(600)],
  ["lock-guard", "phase=locked&guard=1", async (p) => wait(500)],
  ["vault-save-failed", "phase=unlocked&item=twitch&savefail=1", async (p) => wait(700)],
  ["vault-amazon", "phase=unlocked&item=amazon", async (p) => wait(700)],
  ["vault-new-suggested", "phase=unlocked&new=1", async (p) => {
    await p.getByLabel("Title").fill("Kagi");
    await p.getByLabel("Username").fill("maren@okafor.studio");
    await p.getByLabel("Website 1").fill("kagi.com");
    await p.getByText("Suggested", { exact: true }).waitFor();
    await wait(600);
  }],
  ["generator-recent", "phase=unlocked&screen=generator&code=unlock_only", async (p) => {
    await p.getByRole("region", { name: "Recent" }).waitFor();
    await p.locator(".pane-scroll").evaluate((el) => el.scrollTo(0, el.scrollHeight));
    await p.getByRole("button", { name: "Show password for linear.app" }).click();
    await wait(700);
  }],
  ["generator-clear", "phase=unlocked&screen=generator", async (p) => {
    await p.getByRole("region", { name: "Recent" }).waitFor();
    await p.locator(".pane-scroll").evaluate((el) => el.scrollTo(0, el.scrollHeight));
    await p.getByRole("region", { name: "Recent" }).getByRole("button", { name: "Clear" }).click();
    await wait(500);
  }],
  ["generator-empty", "phase=unlocked&screen=generator&recent=0", async (p) => wait(600)],
  ["settings-browser-email", "phase=unlocked&screen=settings&section=browser", async (p) => {
    await p.getByLabel("Default email").fill("maren@okafor.studio");
    await p.getByLabel("Default email").press("Enter");
    await wait(300);
  }],
  ["settings-browser-email-wrong", "phase=unlocked&screen=settings&section=browser", async (p) => {
    await p.getByLabel("Default email").fill("maren@");
    await p.getByLabel("Default email").press("Enter");
    await wait(500);
  }],
  ["settings-code-prompt", "phase=unlocked&screen=settings&section=security&code=always", async (p) => {
    await p.getByRole("radio", { name: "Only to unlock" }).click();
    await wait(600);
  }],
  ["settings-authenticator", "phase=unlocked&screen=settings&section=security", async (p) => {
    await p.locator(".srow", { hasText: "Authenticator" }).getByRole("button", { name: "Replace" }).click();
    await wait(600);
  }],
  ["settings-import-skipped", "phase=unlocked&screen=settings&section=backup&skipped=1", async (p) => {
    await p.getByRole("button", { name: "Import", exact: true }).click();
    await p.getByRole("button", { name: "Choose CSV file" }).click();
    await wait(900);
  }],
  ["ob-import-skipped", "phase=onboarding&step=import&skipped=1", async (p) => {
    await p.getByRole("button", { name: "Choose CSV file" }).click();
    await wait(900);
  }],
];

mkdirSync(OUT, { recursive: true });
const browser = await chromium.launch();
const problems = [];
try {
  for (const size of sizes) {
    const context = await browser.newContext({ viewport: { width: size.width, height: size.height }, deviceScaleFactor: size.dpr });
    for (const [name, query, act] of SCENES) {
      if (filters.length && !filters.some((f) => name.includes(f))) continue;
      const page = await context.newPage();
      page.on("pageerror", (e) => problems.push(`${name}: ${e.message}`));
      page.on("console", (m) => m.type() === "error" && problems.push(`${name}: ${m.text()}`));
      await page.goto(`${BASE}?${query}`);
      await page.waitForSelector(".app");
      await page.evaluate(() => document.fonts.ready);
      await act(page);
      await page.screenshot({ path: `${OUT}${name}-${size.tag}.png` });
      await page.close();
    }
    await context.close();
  }
} finally {
  await browser.close();
}
if (problems.length) console.log(problems.join("\n"));
console.log("done");
