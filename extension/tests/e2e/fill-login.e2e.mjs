// Filling logins from the menu: plain forms, real React, framework-style
// listeners, two-step logins, open shadow roots and the keyboard.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { humanClick, ITEMS, launch, moonOf, openMenuAt, pick, shown, sleep, until, valueOf, waitValue } from "./support.mjs";

const { github } = ITEMS;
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

test("fills a plain form from the menu", async () => {
  const page = await open("https://login.example/plain.html?next=1#top");
  const { rows } = await openMenuAt(page, "#user");
  assert.equal(rows.length, 2);
  assert.match(rows[0].text, /GitHub.*jubarte/);
  assert.match(rows[1].text, /GitHub work.*me@work\.example/);
  await humanClick(page, rows[0].box);
  await waitValue(page, "#user", github.username);
  await waitValue(page, "#pass", github.password);
  const fill = b.requests("fill").at(-1);
  assert.equal(fill.id, github.id);
  assert.equal(fill.url, "https://login.example/plain.html", "query and fragment never leave the browser");
  await until(async () => (await shown(page, "row")).length === 0, 3000, "menu to close");
  await page.close();
});

test("keyboard: ArrowDown opens the menu, Enter fills", async () => {
  const page = await open("https://login.example/plain.html");
  await page.click("#pass");
  await until(async () => (await shown(page, "moon")).length > 0, 6000, "moons");
  await page.keyboard.press("ArrowDown");
  await until(async () => (await shown(page, "row")).length > 0, 6000, "rows");
  await sleep(650);
  await page.keyboard.press("Enter");
  await waitValue(page, "#user", github.username);
  await waitValue(page, "#pass", github.password);
  await page.close();
});

test("Escape closes the menu and keeps focus in the field", async () => {
  const page = await open("https://login.example/plain.html");
  await openMenuAt(page, "#user");
  await page.keyboard.press("Escape");
  await until(async () => (await shown(page, "row")).length === 0, 3000, "menu to close");
  assert.equal(await page.evaluate(() => document.activeElement?.id), "user");
  assert.equal(await valueOf(page, "#user"), "");
  await page.close();
});

test("React controlled inputs see the filled values", async () => {
  const page = await open("https://login.example/react.html");
  await pick(page, "#email", "jubarte");
  await until(async () => (await page.textContent("#state")) === JSON.stringify({ user: github.username, pass: github.password.length }), 6000, "React state");
  await page.click("button[type=submit]");
  assert.deepEqual(JSON.parse(await page.textContent("#sent")), { user: github.username, pass: github.password });
  await page.close();
});

test("Vue and Angular style listeners and React's value tracker notice the fill", async () => {
  const page = await open("https://login.example/emulated.html");
  await pick(page, "#u", "jubarte");
  await waitValue(page, "#p", github.password);
  const model = JSON.parse(await page.textContent("#model"));
  assert.equal(model.u, github.username);
  assert.equal(model.p, github.password);
  assert.ok(model.trackerChanges >= 2, "the input event carries a value the tracker has not seen");
  await page.close();
});

test("two-step login in one page: username first, then password", async () => {
  const page = await open("https://login.example/twostep.html");
  await pick(page, "#e", "jubarte");
  await waitValue(page, "#e", github.username);
  await page.click("#next");
  await pick(page, "#p", "jubarte");
  await waitValue(page, "#p", github.password);
  await page.close();
});

test("two-step login across pages, in Portuguese", async () => {
  const page = await open("https://login.example/step1.html");
  await pick(page, "#id", "jubarte");
  await waitValue(page, "#id", github.username);
  await Promise.all([page.waitForURL("**/step2.html"), page.click("button[type=submit]")]);
  await pick(page, "#senha", "jubarte");
  await waitValue(page, "#senha", github.password);
  await page.close();
});

test("fields that arrive later inside an open shadow root", async () => {
  const page = await open("https://login.example/shadow.html");
  await pick(page, "#u", "jubarte");
  await waitValue(page, "#u", github.username);
  await waitValue(page, "#p", github.password);
  await page.close();
});

test("placeholders and buttons the site draws over its own fields", async () => {
  const page = await open("https://login.example/floating.html");
  const moon = await moonOf(page, "#pass");
  const eye = await page.locator("#eye").boundingBox();
  assert.ok(moon.box.x + moon.box.width <= eye.x, "the moon steps left of the reveal button");
  await pick(page, "#user", "jubarte");
  await waitValue(page, "#user", github.username);
  await waitValue(page, "#pass", github.password);
  await page.close();
});

test("a login form in a modal dialog: the moon is drawn over the dialog and the menu works", async () => {
  // A modal dialog makes everything outside it inert, so a menu living outside could never be clicked.
  const page = await open("https://login.example/modal.html");
  const moon = await moonOf(page, "#user");
  const hit = await page.evaluate(({ x, y }) => {
    const e = document.elementFromPoint(x, y);
    return { tag: e?.localName, inDialog: !!e?.closest("dialog") };
  }, { x: moon.box.x + 10, y: moon.box.y + 10 });
  assert.deepEqual(hit, { tag: "div", inDialog: true }, "the moon, not the field under it, is what a click hits");
  await pick(page, "#user", "jubarte");
  await waitValue(page, "#user", github.username);
  await waitValue(page, "#pass", github.password);
  await page.close();
});
