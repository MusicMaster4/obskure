// End to end with the real pieces: the debug obskure.exe and obskure-host.exe in a folder
// laid out like the install, the built extension loaded from that folder in Playwright's
// Chromium, the native host registered for Chromium only.
//   node app/tests/e2e/real.mjs
// OBSKURE_TEST_DIR sends the app's dialogs, clipboard, shell and printer to files, since
// this runs on a computer in use; no step here touches them. It also turns off the idle
// lock, which counts only Windows input and so would lock under synthetic input.
// Cleans up every folder, process, registry key and TPM key it makes.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { barOn, humanClick, openMenuAt, pick, shown, sleep, until, valueOf, waitValue } from "../../../extension/tests/e2e/support.mjs";
import { appEnv, appPids, connectApp, freePort, kill, makeProfile, startApp, tpmKeys, windowState } from "./lib/app.mjs";
import { buildApp, buildExtension, buildHost, buildUi } from "./lib/build.mjs";
import { developerMode, openChromium } from "./lib/chrome.mjs";
import { install, registerHost, unregisterHost } from "./lib/install.mjs";
import { codeAt } from "./lib/totp.mjs";
import { createVault, expect, gone, lock, seen, unlock } from "./lib/vault.mjs";

function build() {
  buildUi();
  buildExtension();
  buildApp();
  buildHost();
}

let stepStart = Date.now();
function step(name) {
  const now = Date.now();
  console.log(`  ${((now - stepStart) / 1000).toFixed(1)}s`);
  process.stdout.write(`- ${name}`);
  stepStart = now;
}

const PERIOD = 30_000;
/// The codes an authenticator shows around now, for a check that may straddle a step.
const codesNow = (secret) => [-1, 0, 1].map((d) => codeAt(secret, Math.floor(Date.now() / PERIOD) + d));

async function submit(page, next) {
  await Promise.all([page.waitForURL(`**/${next}`), page.click("button[type=submit]")]);
}

async function clickBar(page, label) {
  const button = (await shown(page, "btn")).find((b) => b.text === label);
  expect(button, `the bar has ${label}`);
  await humanClick(page, button.box);
  await until(async () => (await shown(page, "bar")).length === 0, 4000, "the bar to close");
}

/// The app's list filtered by `query`, then the one match opened.
async function find(app, query) {
  const search = app.getByRole("searchbox", { name: "Search" });
  await search.fill(query);
  const option = app.getByRole("option");
  await until(async () => (await option.count()) === 1, 6000, `one match for ${query}`);
  await option.first().click();
}

/// Shows the open item's password, reads it and hides it again.
async function revealed(app) {
  await app.getByRole("button", { name: "Show password" }).first().click();
  const value = app.locator('.ob-obscured[data-state="shown"] .ob-obscured-text').first();
  await seen(value, "a revealed password");
  const text = (await value.textContent()).trim();
  await app.getByRole("button", { name: "Hide password" }).first().click();
  await gone(value, "the password hidden again");
  return text;
}

async function popupSays(popup, text) {
  await seen(popup.getByText(text), `the popup says "${text}"`);
}

async function main() {
  const keysBefore = tpmKeys();
  build();
  const profile = makeProfile();
  const inst = install(join(profile.root, "Obskure"));
  const port = await freePort();
  const env = appEnv(profile, port);
  const chromeProfile = join(profile.root, "chrome");
  const password = "tundra ember pilot lucid violet";
  let app;
  let chrome;
  let attached;
  const started = Date.now();
  try {
    registerHost(inst.manifest);
    process.stdout.write("- start the app");
    app = await startApp(profile, { exe: inst.exe, port });
    let page = app.page;

    step("onboarding");
    const vault = await createVault(page, password);
    const path = await until(async () => (await page.locator(".bsetup-path .mono").textContent()).trim(), 5000, "the extension folder");
    expect(path === inst.extension, `the app shows its extension folder, got ${path}`);

    step("load that folder in Chromium and pair: the same code on both sides");
    chrome = await openChromium({ profile: chromeProfile, extension: path, env });
    await developerMode(chrome.context);
    let popup = await chrome.popup();
    await popup.getByRole("button", { name: "Connect", exact: true }).click();
    const extCode = (await popup.locator(".pp-code").getAttribute("aria-label")).replace(/\D/g, "");
    const appCode = (await page.locator(".pairing-code").getAttribute("aria-label")).replace(/\D/g, "");
    expect(extCode.length === 6 && extCode === appCode, `codes match: extension ${extCode}, app ${appCode}`);
    await page.getByRole("button", { name: "Allow" }).click();
    await seen(page.getByText(/Connected to/), "the app says connected");
    await seen(popup.getByPlaceholder("Search"), "the popup opens its vault view");
    await page.getByRole("button", { name: /Next/ }).click();
    await page.getByRole("button", { name: "Skip" }).click();
    await seen(page.getByRole("button", { name: "Add login" }), "the empty vault");

    step("save a new login from a page, find it in the app");
    const user = "ada@login.example";
    const first = "Tide-Flint-42!river";
    const signin = await chrome.open("https://login.example/plain.html");
    await signin.fill("#user", user);
    await signin.fill("#pass", first);
    await submit(signin, "welcome.html");
    const bar = await barOn(signin);
    expect(/Save login\?/.test(bar.text) && !bar.text.includes(first), `save bar: ${bar.text}`);
    await clickBar(signin, "Save");
    await signin.close();
    await find(page, "login.example");
    await seen(page.locator(".detail").getByText(user), "the saved username in the app");
    expect((await revealed(page)) === first, "the app holds the password typed in the page");

    step("turn on filling when a page opens; fill on load, and by click where the address is not exact");
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("button", { name: "Browser" }).click();
    const autofill = page.getByRole("switch", { name: "Fill when a page opens" });
    expect((await autofill.getAttribute("aria-checked")) === "false", "off until turned on");
    await autofill.click();
    await until(async () => (await autofill.getAttribute("aria-checked")) === "true", 4000, "the switch on");
    await page.getByRole("button", { name: "Vault" }).click();
    const onLoad = await chrome.open("https://login.example/plain.html");
    await waitValue(onLoad, "#user", user);
    await waitValue(onLoad, "#pass", first);
    await sleep(200);
    expect(onLoad.url().endsWith("/plain.html"), "filling never submits");
    await onLoad.close();
    const sso = await chrome.open("https://sso.login.example/plain.html");
    await sleep(800);
    expect((await valueOf(sso, "#pass")) === "", "a related host is not filled on load");
    await pick(sso, "#user", user);
    await waitValue(sso, "#pass", first);

    step("another site gets nothing");
    const evil = await chrome.open("https://login-example.test/plain.html");
    await sleep(800);
    const menu = await openMenuAt(evil, "#user");
    expect(menu.rows.length === 0 && /No logins here/.test(menu.notes[0]?.text), `menu on another site: ${JSON.stringify(menu.notes)}`);
    expect((await valueOf(evil, "#user")) === "" && (await valueOf(evil, "#pass")) === "", "nothing filled");
    await evil.close();

    step("sign up with a generated password");
    const signup = await chrome.open("https://shop.example/signup.html");
    await signup.fill("#nome", "Ada Lovelace");
    await signup.fill("#email", "ada@shop.example");
    await pick(signup, "#s1", "Strong password");
    const generated = await until(async () => (await valueOf(signup, "#s1")) || null, 6000, "a generated password");
    expect(generated.length >= 16 && (await valueOf(signup, "#s2")) === generated, "both fields get the generated password");
    await submit(signup, "welcome.html");
    expect(/Save login\?/.test((await barOn(signup)).text), "a save is offered after signing up");
    await clickBar(signup, "Save");
    await signup.close();
    await find(page, "shop.example");
    expect((await revealed(page)) === generated, "the app saved the generated password");

    step("one-time code");
    const otpSecret = "JBSWY3DPEHPK3PXPJBSWY3DP";
    await page.getByRole("button", { name: "Edit" }).click();
    await page.getByLabel("Authenticator key").fill(otpSecret);
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await seen(page.getByRole("button", { name: /^Code \d{6}/ }), "the item shows its code");
    const otpPage = await chrome.open("https://shop.example/otp.html");
    const otpMenu = await openMenuAt(otpPage, "#code");
    expect(otpMenu.rows.length === 1, `one login with a code, got ${otpMenu.rows.length}`);
    await humanClick(otpPage, otpMenu.rows[0].box);
    const code = await until(async () => (await valueOf(otpPage, "#code")) || null, 6000, "the code");
    expect(codesNow(otpSecret).includes(code), `the page got a current code, ${code}`);
    await otpPage.close();

    step("a changed password is offered as an update");
    const second = "Moss-Ridge-77?harbor";
    const change = await chrome.open("https://login.example/plain.html");
    await waitValue(change, "#pass", first);
    await change.fill("#pass", second);
    await submit(change, "welcome.html");
    expect(/Update password\?/.test((await barOn(change)).text), "an update is offered");
    await clickBar(change, "Update");
    await change.goto("https://login.example/plain.html");
    await waitValue(change, "#pass", second);
    await change.close();

    step("lock in the app: the extension follows");
    await sso.evaluate(() => (window.sameDocument = true));
    await sso.fill("#user", "");
    await sso.fill("#pass", "");
    await lock(page);
    await popupSays(popup, "Unlock Obskure to fill logins.");
    const locked = await openMenuAt(sso, "#user");
    expect(locked.rows.length === 0 && /Locked/.test(locked.notes[0]?.text), "the page menu says locked");

    step("unlock: the extension recovers without a reload");
    await unlock(page, vault);
    await seen(popup.getByPlaceholder("Search"), "the popup is back to the vault");
    await pick(sso, "#user", user);
    await waitValue(sso, "#pass", second);
    expect(await sso.evaluate(() => window.sameDocument === true), "the page was never reloaded");

    step("close Chromium; kill the app and start it again; reopen Chromium");
    await chrome.close();
    chrome = undefined;
    const pid = app.child.pid;
    kill(pid);
    await app.stop();
    app = await startApp(profile, { exe: inst.exe, port });
    page = app.page;
    expect(windowState(app.child.pid) === "visible", "a normal start shows the window");
    await unlock(page, vault);
    chrome = await openChromium({ profile: chromeProfile, extension: inst.extension, env });
    const again = await chrome.open("https://login.example/plain.html");
    await waitValue(again, "#pass", second, 10_000);
    await again.close();

    step("the app dies, the browser starts it through the host, a new extension on disk reloads once");
    inst.bumpExtension("0.1.1");
    const workersBefore = chrome.started.length;
    popup = await chrome.popup();
    await seen(popup.getByPlaceholder("Search"), "the popup in its vault view");
    kill(app.child.pid);
    await app.stop();
    app = undefined;
    await until(() => chrome.started.length > workersBefore, 15_000, "the extension to reload");
    const reloaded = chrome.worker();
    const version = await reloaded.evaluate(() => chrome.runtime.getManifest().version_name);
    expect(version === "0.1.1", `the extension runs the files on disk, got ${version}`);
    attached = await connectApp(port);
    page = attached.page;
    const pids = await until(() => {
      const found = appPids(profile.dataDir);
      return found.length === 1 ? found : null;
    }, 10_000, "one app, started by the host");
    expect(windowState(pids[0]) === "hidden", "the host starts the app in the background");
    popup = await chrome.popup();
    await popupSays(popup, "Unlock Obskure to fill logins.");
    await popup.getByRole("button", { name: "Unlock", exact: true }).click();
    await until(() => windowState(pids[0]) === "visible", 5000, "Unlock in the extension to show the app");
    await unlock(page, vault);
    await seen(popup.getByPlaceholder("Search"), "the reloaded extension reconnects");
    const last = await chrome.open("https://login.example/plain.html");
    await waitValue(last, "#pass", second, 10_000);
    await last.close();
    expect(chrome.started.length === workersBefore + 1, `one reload, saw ${chrome.started.length - workersBefore}`);
    const stored = await chrome.worker().evaluate(() => chrome.storage.local.get("reloadedFor"));
    expect(stored.reloadedFor === "0.1.1", `remembers the reload, ${JSON.stringify(stored)}`);

    step("done");
    console.log(`\npassed in ${((Date.now() - started) / 1000).toFixed(1)}s`);
  } catch (error) {
    console.log("\nFAILED:", error.message);
    const target = attached?.page ?? app?.page;
    const text = await target?.evaluate(() => document.body.innerText).catch(() => null);
    if (text) console.log("app page text:\n" + text);
    if (app) console.log("app output:\n" + app.log());
    process.exitCode = 1;
  } finally {
    // The app first: one the host started holds a copy of Chromium's stdout, so closing
    // Chromium waits for it (see the report on crates/host).
    await app?.stop();
    for (const pid of appPids(profile.dataDir)) kill(pid);
    await chrome?.close().catch(() => {});
    // Closing a DevTools connection to a WebView2 can wait forever; the app is gone by now.
    await Promise.race([attached?.browser.close().catch(() => {}), sleep(3000)]);
    unregisterHost(inst.manifest);
    profile.dispose();
    if (existsSync(profile.root)) {
      console.log("folder left behind:", profile.root);
      process.exitCode = 1;
    }
    const left = tpmKeys().filter((k) => !keysBefore.includes(k));
    if (left.length) {
      console.log("TPM keys left behind:", left);
      process.exitCode = 1;
    }
  }
}

await main();
