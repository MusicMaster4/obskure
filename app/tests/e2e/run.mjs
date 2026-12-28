// End to end: the real debug app, a throwaway vault, the WebView driven over CDP.
//   node app/tests/e2e/run.mjs
// Builds the app with its pages embedded (app/dist too when its sources changed), runs one vault's life
// from onboarding to recovery, and cleans up every folder, process and key it made.
import { createHash } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { connectBridge } from "./lib/bridge.mjs";
import { launchAgain, makeProfile, startApp, tpmKeys, TARGET, windowState } from "./lib/app.mjs";
import { buildApp, buildUi } from "./lib/build.mjs";
import { nextCode, wrongCode } from "./lib/totp.mjs";
import { createVault, expect, gone, lock, readSecret, seen, toast, unlock } from "./lib/vault.mjs";

const sha256 = (text) => createHash("sha256").update(text).digest("hex");

function build() {
  buildUi();
  buildApp(["--example", "bridge-client"]);
}

let stepStart = Date.now();
function step(name) {
  const now = Date.now();
  console.log(`  ${((now - stepStart) / 1000).toFixed(1)}s`);
  process.stdout.write(`- ${name}`);
  stepStart = now;
}

/// The WebView reaches nothing outside the app, even a server on this computer, while
/// the app's own pages and IPC keep working.
async function checkDeadProxy(page) {
  let hits = 0;
  const server = createServer((_, res) => (hits++, res.end("reached")));
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const { port } = server.address();
  const cdp = await page.context().newCDPSession(page);
  try {
    await cdp.send("Page.setBypassCSP", { enabled: true });
    await page.reload();
    await seen(page.getByRole("button", { name: "Create vault" }), "app page after reload");
    const result = await page.evaluate(async (url) => {
      try {
        const res = await fetch(url, { cache: "no-store" });
        return `status ${res.status}: ${await res.text()}`;
      } catch (e) {
        return `failed: ${e}`;
      }
    }, `http://127.0.0.1:${port}/`);
    expect(result.startsWith("failed") && hits === 0, `a local server was reachable: ${result}, hits ${hits}`);
    const ipc = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("get_state").then((s) => s.phase));
    expect(ipc === "onboarding", `IPC still answers, got ${ipc}`);
    // Only what the capability lists: harmless core commands outside it are refused.
    for (const command of ["plugin:app|version", "plugin:path|resolve_directory", "plugin:window|title"]) {
      const answer = await page.evaluate((c) => window.__TAURI_INTERNALS__.invoke(c, { directory: 1, label: "main" }).then(() => "allowed", (e) => String(e)), command);
      expect(/not allowed/i.test(answer), `${command} should be refused, got ${answer}`);
    }
  } finally {
    await cdp.send("Page.setBypassCSP", { enabled: false });
    server.close();
  }
  // Tauri falls back to postMessage without a word if its IPC fetch fails, so watch the
  // requests: after a clean load every call must go to http://ipc.localhost and succeed.
  const ipc = [];
  cdp.on("Network.responseReceived", ({ response }) => response.url.startsWith("http://ipc.localhost/") && ipc.push(`${response.status} ${response.url}`));
  cdp.on("Network.loadingFailed", ({ errorText, requestId }) => ipc.push(`failed ${requestId} ${errorText}`));
  await cdp.send("Network.enable");
  await page.reload();
  await seen(page.getByRole("button", { name: "Create vault" }), "app page after the second reload");
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("get_state"));
  await cdp.send("Network.disable");
  await cdp.detach();
  const ok = ipc.filter((l) => l.startsWith("200 "));
  expect(ok.some((l) => l.endsWith("/get_state")) && ok.length === ipc.length, `IPC goes over its own protocol: ${ipc.join(", ")}`);
}

function clipboard(profile) {
  return JSON.parse(readFileSync(join(profile.testDir, "clipboard.json"), "utf8"));
}

async function waitClipboard(profile, value, what) {
  const want = sha256(value);
  for (let i = 0; i < 50; i += 1) {
    try {
      const board = clipboard(profile);
      if (board.sha256 === want) return board;
    } catch {}
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`clipboard never held ${what}`);
}

function actions(profile) {
  try {
    return readFileSync(join(profile.testDir, "actions.log"), "utf8").split(/\r?\n/).filter(Boolean);
  } catch {
    return [];
  }
}

async function pair(page, bridge) {
  await bridge.event("unpaired");
  bridge.send({ cmd: "pair" });
  const { code } = await bridge.event("code");
  const dialog = page.getByRole("dialog", { name: "Connect Chrome?" });
  await seen(dialog, "pairing dialog");
  const shown = await dialog.locator(".pairing-code").getAttribute("aria-label");
  expect(shown === `Code ${code.split("").join(" ")}`, `app shows ${shown}, extension has ${code}`);
  await dialog.getByRole("button", { name: "Allow" }).click();
  await gone(dialog, "pairing dialog closes");
  await bridge.event("paired");
  bridge.send({ cmd: "hello" });
  await bridge.event("session");
}

async function main() {
  const keysBefore = tpmKeys();
  build();
  const profile = makeProfile();
  const consoleLines = [];
  let app;
  let bridge;
  const watch = (page) => {
    page.on("console", (m) => consoleLines.push(`${m.type()}: ${m.text()}`));
    return page;
  };
  const start = async (args) => {
    app = await startApp(profile, { args });
    return watch(app.page);
  };
  const started = Date.now();
  try {
    process.stdout.write("- start in the background");
    let page = await start(["--background"]);
    expect(windowState(app.child.pid) === "hidden", "a background start shows no window");

    step("a second launch hands over and shows the window");
    expect(launchAgain(profile) === 0, "the second copy exits cleanly");
    await page.waitForTimeout(300);
    expect(windowState(app.child.pid) === "visible", "the running copy shows its window");

    step("the page reaches nothing but the app and its allowed commands");
    await checkDeadProxy(page);
    // The reloads above cut calls short on purpose; only what follows must be clean.
    consoleLines.length = 0;

    step("onboarding");
    const vault = await createVault(page, "tundra ember pilot lucid violet");
    expect(actions(profile).includes("print 8 groups"), "the recovery key went to the printer");
    await page.getByRole("button", { name: "Open extensions" }).click();
    await page.getByRole("button", { name: "Copy path" }).click();
    await seen(page.getByRole("button", { name: "Copied" }), "path copied");
    expect(actions(profile).includes("open_extensions_page"), "extensions page opened");
    const extDir = join(TARGET, "debug", "extension");
    const board = await waitClipboard(profile, extDir, "the extension path");
    expect(board.private === false, "a path is not a secret on the clipboard");
    await page.getByRole("button", { name: /Next/ }).click();

    step("import a CSV and delete it");
    await seen(page.getByRole("heading", { name: "Import" }), "import step");
    const csv = join(profile.testDir, "chrome.csv");
    writeFileSync(csv, "name,url,username,password,note\nAlpha,https://alpha.example/,alice,alpha-pass-1234,\nBeta,https://beta.example/login,bob,beta-pass-5678,a note\n");
    writeFileSync(join(profile.testDir, "dialog.txt"), csv);
    await page.getByRole("button", { name: "Choose CSV file" }).click();
    const remove = page.getByRole("switch", { name: "Delete the file afterwards" });
    expect((await remove.getAttribute("aria-checked")) === "true", "deleting the file is the default");
    await page.getByRole("button", { name: "Import 2 logins" }).click();
    await seen(page.getByText("Added 2 logins."), "import result");
    expect(!existsSync(csv), "the CSV file is gone");
    await page.getByRole("button", { name: "Open the vault" }).click();
    await seen(page.getByRole("listbox"), "vault list");
    expect((await page.getByRole("option").count()) === 2, "two imported logins");

    step("add, reveal, copy");
    const password = "Gq7#nVt2-wPz9!kLs4";
    await page.getByRole("button", { name: "New item" }).click();
    await page.getByLabel("Title").fill("Example");
    await page.getByLabel("Username").fill("e2e-user");
    await page.getByLabel("Password", { exact: true }).fill(password);
    await page.getByLabel("Website 1").fill("example.com");
    await page.getByRole("button", { name: "Add login" }).click();
    await seen(toast(page, "Saved Example"), "added toast");
    expect(!(await page.content()).includes(password), "password is not in the page before reveal");
    await page.getByRole("button", { name: "Show password" }).first().click();
    await seen(page.getByText(password), "revealed password");
    await page.getByRole("button", { name: "Hide password" }).first().click();
    await gone(page.getByText(password), "hidden again");
    await page.getByRole("button", { name: "e2e-user" }).click();
    expect((await waitClipboard(profile, "e2e-user", "the username")).private, "copies carry the private formats");
    await page.locator(".detail-title").click();
    await page.keyboard.press("Control+c");
    await seen(toast(page, "Password copied"), "Ctrl+C copies the password");
    await waitClipboard(profile, password, "the password");

    step("pair a browser and fill");
    bridge = connectBridge(profile.pipe);
    await pair(page, bridge);
    const matched = await bridge.request({ op: "match", url: "https://example.com/login" });
    const item = matched.reply?.items?.find((i) => i.title === "Example");
    expect(matched.ok && item?.username === "e2e-user", `match found the login: ${JSON.stringify(matched)}`);
    const fill = await bridge.request({ op: "fill", id: item.id, url: "https://example.com/login" });
    expect(fill.ok && fill.reply.username === "e2e-user" && fill.reply.password === password, "fill gives the saved login");
    const elsewhere = await bridge.request({ op: "fill", id: item.id, url: "https://evil.example/" });
    expect(!elsewhere.ok && elsewhere.error === "mismatch", `fill refuses another site: ${JSON.stringify(elsewhere)}`);
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("button", { name: "Browser" }).click();
    await seen(page.getByText("Chrome"), "paired browser listed");
    await page.getByRole("button", { name: "Vault" }).click();

    step("lock, wrong code, unlock: the page that showed the password is gone");
    page = watch(await lock(app));
    expect(!(await page.content()).includes(password), "nothing secret left in the page");
    await bridge.next((e) => e.event === "push" && e.push.ev === "locked", "locked push");
    const pw = page.getByLabel("Master password");
    await pw.fill(vault.password);
    await pw.press("Enter");
    await page.getByLabel("Authenticator code").fill(wrongCode(vault.secret));
    await seen(page.getByText(/Wrong code\./), "wrong code message");
    await page.getByLabel("Authenticator code").fill(await nextCode(vault.secret));
    await seen(page.getByRole("listbox"), "vault list after the code");
    await bridge.event("ready");
    bridge.send({ cmd: "hello" });
    await bridge.event("session");

    step("restart the process on a trusted PC");
    await app.stop();
    await bridge.event("closed");
    await bridge.close();
    bridge = undefined;
    page = await start();
    expect(windowState(app.child.pid) === "visible", "a normal start shows the window once loaded");
    await seen(page.getByRole("listbox"), "trusted PC reopened without prompting", 30_000);
    expect((await page.getByRole("option").count()) === 3, "three logins after the restart");

    // Recovery comes before the password change: each authenticator then gives at most
    // three codes, which the one-step drift window allows without waiting.
    step("recover with the recovery key");
    const oldSecret = vault.secret;
    page = watch(await lock(app));
    await page.getByRole("button", { name: "Use recovery key" }).click();
    await page.getByLabel("Master password").fill(vault.password);
    await page.getByLabel("Recovery key").fill(vault.groups.join(""));
    await page.getByRole("button", { name: "Open vault" }).click();
    await seen(page.getByRole("heading", { name: "New authenticator" }), "new authenticator", 30_000);
    vault.secret = await readSecret(page);
    expect(vault.secret !== oldSecret, "recovery replaces the authenticator");
    await page.getByLabel("Code from the app").fill(await nextCode(vault.secret));
    await seen(page.getByRole("listbox"), "vault list after recovery", 30_000);
    expect((await page.getByRole("option").count()) === 3, "three logins after recovery");

    step("change the master password");
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("button", { name: "Change", exact: true }).click();
    const fresh = "quartz meadow signal harbor frost";
    await page.getByLabel("Current password").fill(vault.password);
    await page.getByLabel("New password", { exact: true }).fill(fresh);
    await page.getByLabel("Repeat the new one").fill(fresh);
    await page.locator(".sform").getByLabel("Authenticator code").fill(await nextCode(vault.secret));
    await page.getByRole("button", { name: "Change password" }).click();
    await seen(toast(page, "Master password changed"), "password changed", 30_000);
    await page.getByRole("button", { name: "Vault" }).click();

    step("the old password fails, the new one and the new authenticator open the vault");
    page = watch(await lock(app));
    const gate = page.getByLabel("Master password");
    await gate.fill(vault.password);
    await gate.press("Enter");
    await seen(page.getByText(/Wrong password\./), "the old password is refused");
    vault.password = fresh;
    await unlock(page, vault);

    step("closing hides to the tray and keeps the vault open");
    await page.getByRole("button", { name: "Close" }).click();
    await page.waitForTimeout(300);
    expect(windowState(app.child.pid) === "hidden" && app.child.exitCode === null, "window hidden, app running");
    const phase = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("get_state").then((s) => s.phase));
    expect(phase === "unlocked", `still unlocked behind the tray, got ${phase}`);
    expect(launchAgain(profile) === 0, "a second launch hands over");
    await page.waitForTimeout(300);
    expect(windowState(app.child.pid) === "visible", "and brings the window back");

    const fallback = consoleLines.filter((l) => /IPC custom protocol|postMessage interface/i.test(l));
    expect(fallback.length === 0, `IPC fell back: ${fallback.join(" | ")}`);
    step("done");
    console.log(`\npassed in ${((Date.now() - started) / 1000).toFixed(1)}s`);
  } catch (error) {
    console.log("\nFAILED:", error.message);
    if (consoleLines.length) console.log("console:\n " + consoleLines.join("\n "));
    const text = await app?.page.evaluate(() => document.body.innerText).catch(() => null);
    if (text) console.log("page text:\n" + text);
    if (app) console.log("app output:\n" + app.log());
    process.exitCode = 1;
  } finally {
    await bridge?.close().catch(() => {});
    await app?.stop();
    profile.dispose();
    const left = tpmKeys().filter((k) => !keysBefore.includes(k));
    if (left.length) {
      console.log("TPM keys left behind:", left);
      process.exitCode = 1;
    }
  }
}

await main();
