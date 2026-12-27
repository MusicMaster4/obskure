// Pages coming back from the back-forward cache, and the popup's generator.
// Playwright turns the back-forward cache off; this browser has it on.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { EXT_ID, ITEMS, launch, moonOf, sleep, until, valueOf, waitValue } from "./support.mjs";

const { github } = ITEMS;
let b;

before(async () => {
  b = await launch({ ignoreDefaultArgs: ["--disable-back-forward-cache"] });
});
after(() => b?.close());

async function activeTab() {
  return b.sw.evaluate(async () => (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0].id);
}

/** Talks to the worker the way the popup does. */
async function popupRequest(req) {
  const popup = await b.context.newPage();
  try {
    await popup.goto(`chrome-extension://${EXT_ID}/popup.html`);
    return await popup.evaluate(
      (r) =>
        new Promise((resolve) => {
          const port = chrome.runtime.connect({ name: "popup" });
          port.onMessage.addListener((m) => m.i === 9001 && resolve(m));
          port.postMessage({ ...r, i: 9001 });
        }),
      req,
    );
  } finally {
    await popup.close();
  }
}

test("after Back, the popup acts on the page shown, not the one left", async () => {
  const page = await b.context.newPage();
  await page.goto("https://login.example/plain.html");
  await moonOf(page, "#user");
  await page.evaluate(() => (window.cached = true));
  await page.goto("https://auth.test/frame-login.html");
  await waitValue(page, "#p", ITEMS.frame.password);
  const tabId = await activeTab();
  await page.goBack({ waitUntil: "commit" });
  await until(() => page.evaluate(() => window.cached === true), 4000, "the page to come back from the cache");
  await sleep(400);

  const site = await popupRequest({ t: "site", tabId });
  assert.equal(site.host, "login.example");
  assert.deepEqual(site.items.map((x) => x.id), [github.id, ITEMS.work.id]);
  await page.bringToFront();
  const r = await popupRequest({ t: "fill", tabId, id: github.id });
  assert.equal(r.ok, true);
  await waitValue(page, "#pass", github.password);
  await page.close();
});

test("the generator never copies: Fill puts the password in the field the person was in", async () => {
  // A plain login form: its password field is not a new-password field, but it is the one focused.
  const page = await b.context.newPage();
  await page.goto("https://login.example/plain.html");
  await moonOf(page, "#pass");
  await page.click("#pass");
  await sleep(200);

  const popup = await b.context.newPage();
  await popup.goto(`chrome-extension://${EXT_ID}/popup.html`);
  await popup.getByRole("button", { name: "Generator" }).click();
  await popup.locator(".pp-gen-value").filter({ hasText: /Gen-/ }).waitFor();
  assert.equal(await popup.getByRole("button", { name: "Copy" }).count(), 0, "no way to put it on the clipboard");
  await Promise.all([popup.waitForEvent("close"), popup.getByRole("button", { name: "Fill", exact: true }).click()]);
  assert.match(await valueOf(page, "#pass"), /^Gen-x+$/);
  const kept = b.requests("keep");
  assert.deepEqual(
    kept.map(({ url, password }) => ({ url, password })),
    [{ url: "https://login.example/plain.html", password: await valueOf(page, "#pass") }],
    "in the recent passwords of the site",
  );
  assert.equal(await valueOf(page, "#user"), "");
  await page.close();
});
