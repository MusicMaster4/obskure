// Filling on page load happens only under the rules in docs/PROTOCOL.md:
// exact match, top frame, https, exactly one login, a visible field, and
// autofill on in the app. It never submits.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { ITEMS, launch, pick, sleep, until, valueOf, waitValue } from "./support.mjs";

const { frame, plainHttp } = ITEMS;
let b;

before(async () => {
  b = await launch();
});
after(() => b?.close());

async function open(url) {
  const page = await b.context.newPage();
  await page.goto(url);
  return page;
}

const fillsFor = (url) => b.requests("fill").filter((r) => r.url === url).length;

async function badge() {
  return b.sw.evaluate(async () => {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    return chrome.action.getBadgeText({ tabId: tab.id });
  });
}

test("fills on load when every rule holds, and never submits", async () => {
  const page = await open("https://auth.test/frame-login.html");
  await waitValue(page, "#u", frame.username);
  await waitValue(page, "#p", frame.password);
  await sleep(300);
  assert.equal(await page.textContent("#submits"), "0");
  assert.equal(fillsFor("https://auth.test/frame-login.html"), 1);
});

test("waits for a click when a rule does not hold", async () => {
  const pages = await Promise.all([
    open("https://login.example/plain.html"), // two logins
    open("https://sso.auth.test/frame-login.html"), // same site, other host: not exact
    open("https://shop.example/iframe.html"), // the login form is in a frame
  ]);
  await sleep(1800);
  const [two, sso, shop] = pages;
  assert.equal(await valueOf(two, "#user"), "");
  assert.equal(await valueOf(sso, "#u"), "");
  const inner = shop.frames().find((f) => f.url().startsWith("https://auth.test/"));
  assert.ok(inner, "frame loaded");
  assert.equal(await valueOf(inner, "#u"), "");
  assert.equal(fillsFor("https://login.example/plain.html") + fillsFor("https://sso.auth.test/frame-login.html"), 0);

  // A click is enough everywhere.
  await shop.bringToFront();
  await pick(shop, "#u", frame.username, inner);
  await waitValue(inner, "#u", frame.username);
  await waitValue(inner, "#p", frame.password);
  await pick(sso, "#u", frame.username);
  await waitValue(sso, "#p", frame.password);
  await two.bringToFront();
  await until(async () => (await badge()) === "2", 4000, "badge with the number of logins");
  for (const p of pages) await p.close();
});

test("never fills on load over http, even with one login saved for it", async () => {
  b.setConfig({ items: [ITEMS.github, ITEMS.work, frame, plainHttp] });
  await sleep(400);
  const page = await open("http://legacy.example/legacy.html");
  await sleep(1500);
  assert.equal(await valueOf(page, "#user"), "");
  // The login was saved for http, so a click fills it.
  await pick(page, "#user", plainHttp.username);
  await waitValue(page, "#pass", plainHttp.password);
  await page.close();
});

test("respects autofill turned off in the app", async () => {
  const before = b.requests("status").length;
  b.setConfig({ autofill: false, items: [ITEMS.github, ITEMS.work, frame] });
  await until(() => b.requests("status").length > before, 5000, "status refresh after the vault changed");
  const page = await open("https://auth.test/frame-login.html");
  await sleep(1500);
  assert.equal(await valueOf(page, "#u"), "");
  await page.close();
});
