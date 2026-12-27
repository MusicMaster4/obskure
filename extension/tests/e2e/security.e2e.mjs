// The page is hostile. These are the attacks published against password
// manager extensions in 2025 (DOM-based clickjacking) plus forms nobody can
// see. In each case the fill must not happen, and the page must not learn
// what is saved.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { humanClick, ITEMS, launch, moonOf, openMenuAt, shown, sleep, until, valueOf, waitValue } from "./support.mjs";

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

const fills = () => b.requests("fill").length;

async function assertNotFilled(page, frame = page.mainFrame()) {
  await sleep(700);
  assert.equal(await valueOf(frame, "#user"), "");
  assert.equal(await valueOf(frame, "#pass"), "");
}

test("page scripts cannot see our menu or what it lists", async () => {
  const page = await open("https://login.example/hostile.html");
  const { rows } = await openMenuAt(page, "#user");
  assert.equal(rows.length, 2);
  const seen = await page.evaluate(() => window.attacks.peek());
  assert.equal(seen.host, true);
  assert.equal(seen.shadow, true, "closed shadow root");
  assert.equal(seen.children, 0);
  for (const s of [seen.text, seen.html]) assert.doesNotMatch(s, /jubarte|GitHub|work\.example/);
  assert.deepEqual(seen.values, ["", ""]);
  await page.close();
});

test("a click on our menu made transparent does nothing", async () => {
  const page = await open("https://login.example/hostile.html");
  const { rows } = await openMenuAt(page, "#user");
  const before = fills();
  await page.evaluate(() => window.attacks.fadeHost());
  await humanClick(page, rows[0].box);
  await assertNotFilled(page);
  assert.equal(fills(), before, "no password even left the app");

  // We put our styles back within a second; then the menu is visible and works.
  await page.evaluate(() => window.attacks.stopFading());
  await sleep(1100);
  await humanClick(page, rows[0].box);
  await waitValue(page, "#pass", github.password);
  await page.close();
});

test("a decoy drawn over our menu blocks the click until it goes away", async () => {
  const page = await open("https://login.example/hostile.html");
  const { rows } = await openMenuAt(page, "#user");
  const before = fills();
  await page.evaluate(() => window.attacks.cover());
  await humanClick(page, rows[0].box);
  await assertNotFilled(page);
  assert.equal(fills(), before);

  // Not a broken menu: once nothing covers it, the same click works.
  await page.evaluate(() => document.getElementById("decoy").hidePopover());
  await humanClick(page, rows[0].box);
  await waitValue(page, "#pass", github.password);
  await page.close();
});

test("moving our menu under a resting pointer right before the click does nothing", async () => {
  const page = await open("https://login.example/hostile.html");
  const { rows } = await openMenuAt(page, "#user");
  const r = rows[0].box;
  const target = { x: r.x + r.width / 2, y: r.y + r.height / 2 + 120 };
  await page.mouse.move(target.x, target.y, { steps: 3 });
  await sleep(700);
  const before = fills();
  await page.evaluate(() => window.attacks.shift(120));
  await sleep(60);
  await page.mouse.down();
  await page.mouse.up();
  await assertNotFilled(page);
  assert.equal(fills(), before);

  // After it has stayed put and the pointer moved over it, a click works.
  const moved = (await shown(page, "row"))[0].box;
  assert.ok(Math.abs(moved.y - (r.y + 120)) < 2, "the menu followed its field");
  await humanClick(page, moved);
  await waitValue(page, "#pass", github.password);
  await page.close();
});

test("events made by page script never open the menu", async () => {
  const page = await open("https://login.example/hostile.html");
  await moonOf(page, "#user");
  await page.evaluate(() => window.attacks.synthetic());
  await sleep(800);
  assert.equal((await shown(page, "row")).length + (await shown(page, "note")).length, 0);
  await assertNotFilled(page);
  await page.close();
});

test("forms nobody can see are never filled on load and get no moon", async () => {
  const ways = ["opacity", "offscreen", "clip", "tiny", "covered"];
  const pages = await Promise.all(ways.map((how) => open(`https://auth.test/hidden.html?how=${how}`)));
  // The same page with the form left visible is filled on load, so the rules are met.
  const plain = await open("https://auth.test/hidden.html?how=shown");
  await waitValue(plain, "#pass", ITEMS.frame.password);
  assert.equal(await valueOf(plain, "#news"), "", "the newsletter field is not a login");
  await sleep(1200);
  for (const [i, page] of pages.entries()) {
    for (const sel of ["#user", "#pass", "#news"]) assert.equal(await valueOf(page, sel), "", `${ways[i]}: ${sel}`);
    const field = await page.locator("#pass").boundingBox();
    const moons = await shown(page, "moon");
    const onField = moons.filter((m) => field && m.box.y < field.y + field.height && m.box.y + m.box.height > field.y && m.box.x >= field.x - 2);
    assert.equal(onField.length, 0, `${ways[i]}: moon on a hidden field`);
  }
  assert.equal(b.requests("fill").filter((r) => r.url === "https://auth.test/hidden.html").length, 1, "only the visible form asked for a password");
  for (const p of [...pages, plain]) await p.close();
});

test("a transparent frame over a decoy cannot be used to fill", async () => {
  const page = await open("https://evil.example/evil-frame.html");
  const frame = await until(() => page.frames().find((f) => f.url() === "https://login.example/plain.html"), 6000, "frame");
  const { rows } = await openMenuAt(page, "#user", frame);
  const before = fills();
  await humanClick(page, rows[0].box);
  await assertNotFilled(page, frame);
  assert.equal(fills(), before);

  // The same frame, visible, works.
  await page.evaluate(() => (document.getElementById("victim").style.opacity = "1"));
  await humanClick(page, rows[0].box);
  await waitValue(frame, "#pass", github.password);
  await page.close();
});
