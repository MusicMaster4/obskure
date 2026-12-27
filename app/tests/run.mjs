// Interaction tests against the in-browser mock, headless.
//   node app/tests/run.mjs [name filter]
// Starts its own Vite dev server on a free port and stops it at the end.
import { chromium } from "playwright";
import { createServer } from "vite";
import { fileURLToPath } from "node:url";
import { checkContrast, checkFocus } from "./a11y.mjs";

const appDir = fileURLToPath(new URL("..", import.meta.url));
const filter = process.argv[2];
const PASSWORD = "tP8#vK2qLm!9xWr4Zs";

const tests = [];
const test = (name, fn) => tests.push({ name, fn });

class Failure extends Error {}
function expect(ok, message) {
  if (!ok) throw new Failure(message);
}
async function gone(locator, message, timeout = 3000) {
  try {
    await locator.waitFor({ state: "detached", timeout });
  } catch {
    throw new Failure(message);
  }
}
async function seen(locator, message, timeout = 4000) {
  try {
    await locator.first().waitFor({ state: "visible", timeout });
  } catch {
    throw new Failure(message);
  }
}
const options = (page) => page.getByRole("option");
const toast = (page, text) => page.locator(".ob-toast", { hasText: text });

// Onboarding

test("onboarding start to finish", async (page, open) => {
  await open("phase=onboarding&latency=0.05");
  await page.getByRole("button", { name: "Create vault" }).click();
  await seen(page.getByRole("heading", { name: "Master password" }), "password step");
  const cont = page.getByRole("button", { name: "Continue" });
  await page.getByLabel("Master password", { exact: true }).fill("short");
  await page.getByLabel("Repeat it").fill("short");
  await page.waitForTimeout(250);
  expect(await cont.isDisabled(), "Continue stays off for a weak password");
  await page.getByRole("button", { name: "Suggest one" }).click();
  await cont.click();

  await seen(page.getByRole("heading", { name: "Authenticator" }), "authenticator step");
  await seen(page.getByRole("img", { name: /QR code/ }), "QR code");
  await page.getByRole("button", { name: /Show key/ }).click();
  await seen(page.getByLabel("Authenticator key"), "key text behind the toggle");
  expect((await page.getByRole("img", { name: /QR code/ }).count()) === 0, "key takes the place of the QR code");
  const back = page.getByRole("button", { name: "Show QR code" });
  expect(await back.evaluate((el) => el === document.activeElement), "focus stays on the toggle");
  await back.click();
  await seen(page.getByRole("img", { name: /QR code/ }), "QR code back");
  await page.getByLabel("Code from the app").fill("000000");
  await seen(page.getByText("Wrong code."), "wrong code message");
  await page.getByLabel("Code from the app").fill("123456");

  await seen(page.getByRole("heading", { name: "Recovery key" }), "recovery step");
  const groups = await page.locator(".rk-chars").allTextContents();
  expect(groups.length === 8 && groups.every((g) => /^[0-9A-Z]{4}$/.test(g)), `eight groups, got ${groups.join(" ")}`);
  await page.getByRole("button", { name: "I saved it" }).click();
  await seen(page.getByRole("heading", { name: "Check the key" }), "check step");
  const labels = await page.locator(".answer .ob-field-label").allTextContents();
  const asked = labels.map((l) => Number(l.replace(/\D/g, "")) - 1);
  const fields = page.locator(".answer input");
  await fields.nth(0).fill("ZZZZ");
  await fields.nth(1).fill(groups[asked[1]]);
  await page.getByRole("button", { name: "Create vault" }).click();
  await seen(page.getByText("Those groups don't match your key."), "wrong answer message");
  await fields.nth(0).fill(groups[asked[0]].toLowerCase());
  await page.getByRole("button", { name: "Create vault" }).click();

  await seen(page.getByRole("heading", { name: "Browser" }), "browser step");
  await page.getByRole("button", { name: "Open extensions" }).click();
  await page.getByRole("button", { name: "Copy path" }).click();
  await page.getByRole("button", { name: "Allow" }).click({ timeout: 5000 });
  await seen(page.getByText("Connected to Chrome."), "connected");
  await page.getByRole("button", { name: /Next/ }).click();

  await seen(page.getByRole("heading", { name: "Import" }), "import step");
  await page.getByRole("button", { name: "Choose CSV file" }).click();
  await page.getByRole("button", { name: /^Import \d+ logins$/ }).click();
  await seen(page.getByText(/^Added \d+ logins\.$/), "import result");
  await page.getByRole("button", { name: "Open the vault" }).click();
  await seen(page.getByRole("listbox"), "vault list");
  expect((await options(page).count()) === 14, "imported logins are listed");
});

test("I have a vault: recovery from a file", async (page, open) => {
  await open("phase=onboarding&latency=0.05");
  await page.getByRole("button", { name: "I have a vault" }).click();
  const openVault = page.getByRole("button", { name: "Open vault" });
  expect(await openVault.isDisabled(), "needs a file first");
  await page.getByRole("button", { name: "Choose vault file" }).click();
  await seen(page.getByText("D:\\Backup\\Obskure\\vault.obsk"), "picked path shown");
  await page.getByLabel("Master password").fill("my long passphrase");
  await page.getByLabel("Recovery key").fill("abcd");
  expect(await openVault.isDisabled(), "short key keeps Open vault off");
  await page.getByLabel("Recovery key").fill("1234-5678-9ABC-DEFG-HJKM-NPQR-STVW-XYZ0");
  expect((await page.getByLabel("Recovery key").inputValue()) === "1234 5678 9ABC DEFG HJKM NPQR STVW XYZ0", "key is grouped");
  await openVault.click();
  await seen(page.getByRole("heading", { name: "New authenticator" }), "new authenticator");
  await page.getByLabel("Code from the app").fill("123456");
  await seen(page.getByRole("heading", { name: "Browser" }), "browser step after recovery");
  await page.getByRole("button", { name: "Open the vault" }).click();
  await seen(page.getByRole("listbox"), "vault list");
});

// Gate

test("unlock: wrong password, wrong code, then in", async (page, open) => {
  await open("phase=locked&latency=0.05");
  const pw = page.getByLabel("Master password");
  await pw.fill("wrong horse");
  await pw.press("Enter");
  await seen(page.getByText("Wrong password. 4 tries left."), "wrong password message");
  expect((await pw.inputValue()) === "", "password field cleared after a miss");
  await pw.fill("correct horse battery");
  await pw.press("Enter");
  const code = page.getByLabel("Authenticator code");
  await seen(code, "code step");
  await code.fill("000000");
  await seen(page.getByText("Wrong code. 4 tries left."), "wrong code message");
  await code.fill("123456");
  await seen(page.getByRole("listbox"), "vault list after the code");
});

test("five wrong codes go back to the password", async (page, open) => {
  await open("phase=code&latency=0");
  const code = page.getByLabel("Authenticator code");
  for (let i = 0; i < 5; i += 1) {
    await code.fill("000000");
    await page.waitForFunction(() => !document.querySelector(".ob-code-input")?.disabled);
    if (i < 4) await seen(page.getByText(`Wrong code. ${4 - i} ${4 - i === 1 ? "try" : "tries"} left.`), `try ${i + 1}`);
  }
  await seen(page.getByText("Too many wrong codes. Enter your password again."), "back to step one");
  await seen(page.getByLabel("Master password"), "password field");
});

test("code step expires after two minutes", async (page, open) => {
  await page.clock.install();
  await open("phase=code&latency=0");
  await seen(page.getByLabel("Authenticator code"), "code step");
  await page.clock.fastForward(121_000);
  await seen(page.getByText("The code step timed out. Enter your password again."), "timeout notice");
});

test("throttling counts down and lets go", async (page, open) => {
  await open("phase=locked&throttle=2");
  await seen(page.getByText(/Too many tries\. Try again in 0:0[12]\./), "countdown");
  expect(await page.getByLabel("Master password").isDisabled(), "field disabled while throttled");
  await page.waitForFunction(() => !document.querySelector("input[aria-label='Master password']")?.disabled, null, { timeout: 4000 });
});

test("vault from another computer asks for the recovery key", async (page, open) => {
  await open("phase=locked&recovery=1&latency=0.05");
  await seen(page.getByText(/made on another computer/), "explains why");
  await page.getByLabel("Master password").fill("my long passphrase");
  await page.getByLabel("Recovery key").fill("0000 0000 0000 0000 0000 0000 0000 000");
  expect(await page.getByRole("button", { name: "Open vault" }).isDisabled(), "31 characters is not enough");
});

// Secrets

test("reveal, auto-hide after 30 s, hide on blur and on lock", async (page, open) => {
  await page.clock.install();
  await open("phase=unlocked&item=github&code=unlock_only&latency=0");
  expect(!(await page.content()).includes(PASSWORD), "password is not in the page before reveal");
  await page.getByRole("button", { name: "Show password" }).first().click();
  await seen(page.getByText(PASSWORD), "revealed password");
  await page.clock.fastForward(29_000);
  expect(await page.getByText(PASSWORD).isVisible(), "still shown at 29 s");
  await page.clock.fastForward(2_000);
  await gone(page.getByText(PASSWORD), "hidden again after 30 s");

  await page.getByRole("button", { name: "Show password" }).first().click();
  await seen(page.getByText(PASSWORD), "revealed again");
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await gone(page.getByText(PASSWORD), "hidden on window blur");

  await page.getByRole("button", { name: "Show password" }).first().click();
  await seen(page.getByText(PASSWORD), "revealed a third time");
  await page.keyboard.press("Control+L");
  await seen(page.getByLabel("Master password"), "locked");
  expect(!(await page.content()).includes(PASSWORD), "password left the page on lock");
});

test("history shows old passwords and drops them on close", async (page, open) => {
  await open("phase=unlocked&item=github&code=unlock_only&latency=0");
  await page.getByRole("button", { name: "History (3)" }).click();
  await seen(page.getByRole("region", { name: "Password history" }), "history panel");
  expect((await page.locator(".history-row").count()) === 3, "three entries");
  await page.getByRole("button", { name: "Hide history" }).click();
  await gone(page.locator(".history"), "history closed");
});

test("copy: click a value, Ctrl+C and Ctrl+B", async (page, open) => {
  await open("phase=unlocked&item=github&code=unlock_only&latency=0");
  await page.getByRole("button", { name: "marenokafor" }).click();
  await seen(page.locator(".drow.is-copied", { hasText: "Copied" }), "row says Copied");
  await seen(page.locator(".drow-drain"), "drain bar runs");
  await page.locator(".detail-title").click();
  await page.keyboard.press("Control+c");
  await seen(toast(page, "Password copied"), "Ctrl+C copies the password");
  await page.keyboard.press("Control+b");
  await seen(toast(page, "Username copied"), "Ctrl+B copies the username");
});

test("code_required: prompt, wrong code, retry the reveal, cancel", async (page, open) => {
  await open("phase=unlocked&item=github&code=always&latency=0");
  await page.getByRole("button", { name: "Show password" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Authenticator code" });
  await seen(dialog, "code prompt");
  await dialog.getByLabel("Authenticator code").fill("000000");
  await seen(dialog.getByText("Wrong code."), "wrong code in the prompt");
  await dialog.getByLabel("Authenticator code").fill("123456");
  await gone(dialog, "prompt closes");
  await seen(page.getByText(PASSWORD), "the reveal ran again and worked");

  await page.getByRole("button", { name: "Hide password" }).first().click();
  await gone(page.getByText(PASSWORD), "hidden");
  await page.getByRole("button", { name: "Show password" }).first().click();
  await seen(dialog, "asked again with codeForSecrets always");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await gone(dialog, "cancel closes the prompt");
  expect(!(await page.getByText(PASSWORD).isVisible()), "nothing revealed after cancel");
  expect((await page.locator('.ob-toast[data-tone="bad"]').count()) === 0, "cancel is not an error");

  await page.locator(".detail-title").click();
  await page.keyboard.press("Control+c");
  await seen(dialog, "copy asks too");
  await dialog.getByLabel("Authenticator code").fill("654321");
  await seen(toast(page, "Password copied"), "copy ran after the code");
});

// Items

test("edit in place and add a new login", async (page, open) => {
  await open("phase=unlocked&item=github&latency=0");
  await page.getByRole("button", { name: "Edit" }).click();
  await page.getByLabel("Username").fill("maren-ok");
  await page.getByRole("button", { name: "Save" }).click();
  await seen(toast(page, "Saved GitHub"), "saved toast");
  await seen(page.getByRole("button", { name: "maren-ok" }), "new username shown");

  await page.keyboard.press("Control+n");
  await page.getByLabel("Title").fill("Hacker News");
  await page.getByLabel("Website 1").fill("news.ycombinator.com");
  await page.getByRole("button", { name: "Generate" }).click();
  await page.waitForFunction(() => [...document.querySelectorAll(".editor input")].some((i) => i.value.length === 20));
  await page.getByRole("button", { name: "Add login" }).click();
  await seen(toast(page, "Saved Hacker News"), "added toast");
  await seen(page.getByRole("option", { name: /Hacker News/, selected: true }), "new item selected");
});

test("editor: Esc cancels, empty title is caught, bad key is explained", async (page, open) => {
  await open("phase=unlocked&item=github&latency=0");
  await page.keyboard.press("Control+e");
  await seen(page.getByLabel("Title"), "editor open");
  await page.keyboard.press("Escape");
  await gone(page.getByLabel("Title"), "Esc closes the editor");

  await page.keyboard.press("Control+n");
  await page.getByRole("button", { name: "Add login" }).click();
  await seen(page.getByText("Add a title."), "title required");
  await page.getByLabel("Title").fill("Test");
  await page.getByLabel("Authenticator key").fill("not a key!");
  await page.getByRole("button", { name: "Add login" }).click();
  await seen(page.getByText("Use the key or the otpauth:// link from the site."), "otp validation");
});

test("delete with undo, restore and purge", async (page, open) => {
  await open("phase=unlocked&item=spotify&latency=0");
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await seen(toast(page, "Deleted Spotify"), "deleted toast");
  await gone(page.getByRole("option", { name: /Spotify/ }), "gone from the list");
  await toast(page, "Deleted Spotify").getByRole("button", { name: "Undo" }).click();
  await seen(page.getByRole("option", { name: /Spotify/, selected: true }), "back and selected");

  await page.getByRole("button", { name: "Deleted" }).click();
  await seen(page.getByRole("heading", { name: "Deleted" }), "deleted screen");
  await page.locator(".deleted-row", { hasText: "Myspace" }).getByRole("button", { name: "Restore" }).click();
  await seen(toast(page, "Restored Myspace"), "restored toast");
  await page.getByRole("button", { name: "Delete Old forum now" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await seen(page.getByText("Nothing deleted."), "purged");
  await page.keyboard.press("Escape");
  await seen(page.getByRole("listbox"), "Esc goes back to the vault");
});

test("search filters as you type", async (page, open) => {
  await open("phase=unlocked&latency=0");
  await seen(page.getByRole("listbox"), "list");
  await page.keyboard.press("Control+k");
  expect(await page.getByRole("searchbox", { name: "Search" }).evaluate((el) => el === document.activeElement), "Ctrl+K focuses search");
  await page.keyboard.type("payp");
  await page.waitForFunction(() => document.querySelectorAll("[role='option']").length === 1);
  await seen(page.getByRole("option", { name: /PayPal/, selected: true }), "first match selected");
  await page.getByRole("searchbox").fill("zzzz");
  await seen(page.getByText("Nothing matches “zzzz”."), "no matches");
  await page.getByRole("searchbox").press("Escape");
  expect((await options(page).count()) > 20, "Esc clears the search");
  await page.getByRole("searchbox").fill("okafor.studio");
  await page.waitForFunction(() => document.querySelectorAll("[role='option']").length === 4);
});

test("keyboard: arrows, slash, new, lock", async (page, open) => {
  await open("phase=unlocked&item=airbnb&latency=0");
  await page.getByRole("option", { name: /Airbnb/ }).click();
  await page.keyboard.press("ArrowDown");
  await seen(page.getByRole("option", { name: /Amazon/, selected: true }), "ArrowDown moves the selection");
  expect(await page.getByRole("option", { name: /Amazon/ }).evaluate((el) => el === document.activeElement), "focus follows");
  await page.keyboard.press("ArrowUp");
  await seen(page.getByRole("option", { name: /Airbnb/, selected: true }), "ArrowUp moves back");
  await page.keyboard.press("/");
  expect(await page.getByRole("searchbox").evaluate((el) => el === document.activeElement), "/ focuses search");
  await page.keyboard.press("ArrowDown");
  await seen(page.getByRole("option", { name: /Amazon/, selected: true }), "arrows work from the search box");
  await page.keyboard.press("Control+n");
  await seen(page.getByRole("button", { name: "Add login" }), "Ctrl+N opens a new item");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+l");
  await seen(page.getByLabel("Master password"), "Ctrl+L locks");
});

test("shortcuts from other screens and Esc backs out", async (page, open) => {
  await open("phase=unlocked&screen=generator&latency=0");
  await page.keyboard.press("Escape");
  await seen(page.getByRole("listbox"), "Esc on the generator goes to the vault");
  await page.getByRole("button", { name: "Settings" }).click();
  await page.keyboard.press("Control+k");
  await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Search");
  await page.getByRole("button", { name: "Health" }).click();
  await page.keyboard.press("Control+n");
  await seen(page.getByRole("button", { name: "Add login" }), "Ctrl+N from Health opens a new item");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Generator" }).click();
  await page.getByRole("button", { name: "Vault" }).click();
  expect((await page.getByRole("button", { name: "Add login" }).count()) === 0, "the new-item request is used once");

  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Change" }).click();
  await seen(page.getByLabel("Current password"), "inline form open");
  await page.keyboard.press("Escape");
  await gone(page.getByLabel("Current password"), "Esc closes the inline form first");
  await seen(page.getByRole("heading", { name: "Settings" }), "and stays in Settings");
});

test("pairing dialog does not put Allow one Enter away", async (page, open) => {
  await open("phase=unlocked&pairing=1&latency=0");
  const dialog = page.getByRole("dialog", { name: "Connect Chrome?" });
  await seen(dialog, "pairing dialog");
  expect(await dialog.evaluate((el) => el === document.activeElement), "focus starts on the dialog itself");
  await page.keyboard.press("Escape");
  await gone(dialog, "Esc denies");
});

test("generator copies and follows its options", async (page, open) => {
  await open("phase=unlocked&screen=generator&latency=0");
  const out = page.getByLabel("Generated password");
  await page.waitForFunction(() => (document.querySelector(".gen-value")?.textContent ?? "").trim().length === 20);
  await page.getByRole("switch", { name: "Symbols" }).click();
  await page.waitForFunction(() => /^[A-Za-z0-9]{20}$/.test((document.querySelector(".gen-value")?.textContent ?? "").trim()));
  await page.getByRole("radio", { name: "Words" }).click();
  await page.waitForFunction(() => (document.querySelector(".gen-value")?.textContent ?? "").split("-").length === 5);
  await page.getByRole("button", { name: "Copy" }).click();
  await seen(page.getByRole("button", { name: "Copied" }), "copied state");
  expect((await out.textContent()).length > 10, "a value is shown");
});

test("settings change and survive a reload of the section", async (page, open) => {
  await open("phase=unlocked&screen=settings&section=security&latency=0");
  await page.getByLabel("Lock after").selectOption("30");
  await page.getByRole("radio", { name: "Every time" }).click();
  await page.getByRole("button", { name: "Browser" }).click();
  await page.getByRole("button", { name: "Security" }).click();
  expect((await page.getByLabel("Lock after").inputValue()) === "30", "auto-lock saved");
  expect((await page.getByRole("radio", { name: "Every time" }).getAttribute("aria-checked")) === "true", "code setting saved");
  await page.getByRole("button", { name: "Change" }).click();
  await page.getByLabel("Current password").fill("wrong pass");
  await page.getByLabel("New password", { exact: true }).fill("tundra ember pilot lucid violet");
  await page.getByLabel("Repeat the new one").fill("tundra ember pilot lucid violet");
  await page.locator(".sform").getByLabel("Authenticator code").fill("123456");
  await page.getByRole("button", { name: "Change password" }).click();
  await seen(page.getByText("Wrong password."), "wrong current password");
});

test("update indicator leads to the install button", async (page, open) => {
  // A small latency keeps "downloading" on screen long enough to see.
  await open("phase=unlocked&update=available&latency=0.5");
  await page.getByRole("button", { name: "Update to 0.2.0" }).click();
  await seen(page.getByText("Version 0.2.0 is ready"), "updates section");
  await page.getByRole("button", { name: "Update", exact: true }).click();
  await seen(page.getByText("Downloading 0.2.0"), "downloading");
});

test("pairing request over the vault", async (page, open) => {
  await open("phase=unlocked&pairing=1&latency=0");
  const dialog = page.getByRole("dialog", { name: "Connect Chrome?" });
  await seen(dialog, "pairing dialog");
  await seen(dialog.getByText("482 913"), "grouped code");
  await dialog.getByRole("button", { name: "Allow" }).click();
  await gone(dialog, "closes after Allow");
});

// Quality floor

test("text contrast is at least 4.5:1", async (page, open) => {
  const screens = [
    "phase=locked",
    "phase=locked&throttle=40",
    "phase=code",
    "phase=onboarding&step=password",
    "phase=onboarding&step=recovery",
    "phase=unlocked&item=steam",
    "phase=unlocked&screen=generator",
    "phase=unlocked&screen=health",
    "phase=unlocked&screen=settings&section=security",
    "phase=unlocked&screen=settings&section=browser",
    "phase=unlocked&screen=settings&section=updates&update=available",
    "phase=unlocked&screen=deleted",
    "phase=unlocked&empty=1",
  ];
  const problems = [];
  for (const q of screens) {
    await open(`${q}&latency=0`);
    await page.waitForTimeout(500);
    for (const p of await checkContrast(page)) problems.push(`${q}: ${p}`);
  }
  expect(problems.length === 0, `low contrast:\n  ${problems.join("\n  ")}`);
});

test("every focusable control shows focus", async (page, open) => {
  const screens = ["phase=locked", "phase=unlocked&item=github", "phase=unlocked&screen=settings", "phase=unlocked&screen=generator", "phase=onboarding&step=password"];
  const problems = [];
  for (const q of screens) {
    await open(`${q}&latency=0`);
    await page.waitForTimeout(300);
    for (const p of await checkFocus(page, 40)) problems.push(`${q}: ${p}`);
  }
  expect(problems.length === 0, `focus not visible:\n  ${problems.join("\n  ")}`);
});

// Runner

const server = await createServer({ root: appDir, logLevel: "error", server: { port: 0, strictPort: false, host: "localhost" } });
await server.listen();
const base = server.resolvedUrls.local[0];
const browser = await chromium.launch();
const started = Date.now();
const chosen = tests.filter((t) => !filter || t.name.includes(filter));
const results = [];

async function runOne(t) {
  const context = await browser.newContext({ viewport: { width: 1080, height: 720 } });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(5000);
  const open = async (query) => {
    await page.goto(`${base}?${query}`);
    await page.waitForSelector(".app");
  };
  const t0 = Date.now();
  try {
    await t.fn(page, open);
    if (errors.length) throw new Failure(`page error: ${errors[0]}`);
    results.push({ name: t.name, ok: true, ms: Date.now() - t0 });
  } catch (e) {
    results.push({ name: t.name, ok: false, ms: Date.now() - t0, error: e instanceof Failure ? e.message : String(e.message ?? e).split("\n")[0] });
  } finally {
    await context.close();
  }
}

const queue = [...chosen];
await Promise.all(
  Array.from({ length: 6 }, async () => {
    while (queue.length) await runOne(queue.shift());
  }),
);
await browser.close();
await server.close();

for (const r of results.sort((a, b) => chosen.findIndex((t) => t.name === a.name) - chosen.findIndex((t) => t.name === b.name))) {
  console.log(`${r.ok ? "ok  " : "FAIL"} ${r.name} (${r.ms} ms)${r.ok ? "" : `\n     ${r.error}`}`);
}
const failed = results.filter((r) => !r.ok).length;
console.log(`\n${results.length - failed} passed, ${failed} failed in ${((Date.now() - started) / 1000).toFixed(1)} s`);
process.exit(failed ? 1 : 0);
