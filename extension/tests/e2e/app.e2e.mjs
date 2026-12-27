// The worker and popup against the app: pairing (denied, then allowed with
// the same code on both sides), lock and unlock, the app not running, and a
// a reload when the app has another extension version on disk.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { EXT_ID, launch, openMenuAt, sleep, until } from "./support.mjs";

let b;
let popup;

before(async () => {
  b = await launch({ paired: false, config: { allow: "deny" } });
  popup = await b.context.newPage();
  await popup.goto(`chrome-extension://${EXT_ID}/popup.html`);
});
after(() => b?.close());

const button = (name) => popup.getByRole("button", { name, exact: true });
const outFrames = (t) => b.log().filter((e) => e.dir === "out" && e.frame?.t === t).length;

test("pairing: a denied request, then an allowed one showing the app's code", async () => {
  await button("Connect").click();
  await popup.getByText("Not allowed in Obskure, or the code ran out.").waitFor();

  b.setConfig({ allow: "wait" });
  await button("Try again").click();
  const shownCode = await popup.locator(".pp-code").getAttribute("aria-label");
  const codes = b.log().filter((e) => e.dir === "pairing");
  assert.equal(codes.length, 2);
  assert.equal(shownCode, `Code ${codes[1].code}`);
  assert.match(codes[1].code, /^\d{3} \d{3}$/);

  b.setConfig({ allow: "allow" });
  await popup.getByPlaceholder("Search").waitFor();
  const stored = await b.sw.evaluate(() => chrome.storage.local.get(null));
  assert.deepEqual(Object.keys(stored).sort(), ["pairing"], "nothing but the pairing key is stored");
  assert.match(stored.pairing.id, /^[0-9a-f]{32}$/);
  assert.equal(Buffer.from(stored.pairing.key, "base64").length, 32);
});

test("the vault locks and unlocks with the app", async () => {
  const page = await b.context.newPage();
  await page.goto("https://login.example/plain.html");
  b.setConfig({ locked: true });
  await popup.getByText("Unlock Obskure to fill logins.").waitFor();
  const { rows, notes } = await openMenuAt(page, "#user");
  assert.equal(rows.length, 0);
  assert.match(notes[0].text, /Locked/);

  await button("Unlock").click();
  await until(() => b.log().some((e) => e.dir === "in" && e.frame?.t === "open"), 4000, "the app to be brought forward");

  b.setConfig({ locked: false });
  await popup.getByPlaceholder("Search").waitFor();
  await page.close();
});

test("Lock in the popup locks the app", async () => {
  await popup.getByPlaceholder("Search").waitFor();
  await button("Lock").click();
  await until(() => b.requests("lock").length === 1, 4000, "lock request");
  await popup.getByText("Unlock Obskure to fill logins.").waitFor();
  b.setConfig({ locked: false });
  await popup.getByPlaceholder("Search").waitFor();
});

test("the app not running, then started again", async () => {
  b.setConfig({ offline: true, kick: Date.now() });
  await popup.getByText("Start Obskure on this computer.").waitFor({ timeout: 10000 });
  b.setConfig({ offline: false });
  const sessions = outFrames("session");
  await button("Try again").click();
  await popup.getByPlaceholder("Search").waitFor({ timeout: 10000 });
  assert.equal(outFrames("session"), sessions + 1);
});

// With Developer mode off, Chromium disables an unpacked extension when it
// calls chrome.runtime.reload(), so this test counts the calls instead.
// app/tests/e2e/real.mjs turns Developer mode on, as everyone who loads an
// unpacked extension has, and checks a real reload picks up the new files.
test("reloads once per version when the app has another extension version on disk", async () => {
  const sw = b.sw;
  await sw.evaluate(() => {
    globalThis.reloads = 0;
    chrome.runtime.reload = () => {
      globalThis.reloads += 1;
    };
  });
  const reloads = () => sw.evaluate(() => globalThis.reloads);
  b.setConfig({ disk: "0.2.0", update: "0.2.0" });
  await until(async () => (await reloads()) === 1, 6000, "a reload for 0.2.0");
  assert.equal((await sw.evaluate(() => chrome.storage.local.get("reloadedFor"))).reloadedFor, "0.2.0");

  // The app keeps reporting 0.2.0 after a reconnect: no second reload.
  const statuses = b.requests("status").length;
  b.setConfig({ kick: Date.now() });
  await until(() => b.requests("status").length > statuses, 8000, "status after reconnecting");
  await sleep(500);
  assert.equal(await reloads(), 1);

  b.setConfig({ disk: "0.3.0", update: "0.3.0" });
  await until(async () => (await reloads()) === 2, 6000, "a reload for 0.3.0");
});

test("Chrome has nothing to complain about", async () => {
  const page = await b.context.newPage();
  await page.goto("chrome://extensions");
  // Chrome only collects warnings in developer mode, and only from then on.
  const info = await page.evaluate(async (id) => {
    await chrome.developerPrivate.updateProfileConfiguration({ inDeveloperMode: true });
    await chrome.developerPrivate.reload(id, { failQuietly: true });
    await new Promise((r) => setTimeout(r, 1000));
    return chrome.developerPrivate.getExtensionInfo(id);
  }, EXT_ID);
  assert.deepEqual(info.manifestErrors.map((e) => e.message), []);
  assert.deepEqual(info.runtimeErrors.map((e) => e.message), []);
  await page.close();
});
