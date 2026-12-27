// The page is hostile. These are the attacks published against password
// manager extensions in 2025 (DOM-based clickjacking) plus forms nobody can
// see. In each case the fill must not happen, and the page must not learn
// what is saved.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { EXT_ID, humanClick, ITEMS, launch, moonOf, openMenuAt, shown, sleep, until, valueOf, waitValue } from "./support.mjs";

const { frame: frameItem } = ITEMS;

const { github } = ITEMS;
let b;

before(async () => {
  b = await launch({ headers: { "/sandboxed.html": { "content-security-policy": "sandbox allow-scripts allow-forms" } } });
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

test("a sandboxed document at the site's own address is never filled, even when every autofill rule holds", async () => {
  // auth.test has exactly one login, so the same form there without the sandbox is filled on load.
  const page = await open("https://auth.test/sandboxed.html");
  await sleep(1800);
  assert.equal(await valueOf(page, "#u"), "");
  assert.equal(await page.textContent("#stolen"), "");
  assert.equal((await shown(page, "moon")).length, 0, "no moon in a document whose origin is opaque");
  assert.equal(b.requests("fill").filter((r) => r.url === "https://auth.test/sandboxed.html").length, 0);
  await page.close();
});

test("a login form below the fold is not filled on load, only once it is on screen", async () => {
  const page = await open("https://auth.test/below.html");
  await sleep(1800);
  assert.equal(await valueOf(page, "#p"), "");
  assert.equal(b.requests("fill").filter((r) => r.url === "https://auth.test/below.html").length, 0, "no password even left the app");
  await page.locator("#p").scrollIntoViewIfNeeded();
  await waitValue(page, "#p", frameItem.password);
  await page.close();
});

test("a page that defines custom elements before we arrive still cannot read our menu", async () => {
  const page = await open("https://login.example/defined-host.html");
  const { rows } = await openMenuAt(page, "#user");
  assert.equal(rows.length, 2);
  assert.deepEqual(await page.evaluate(() => window.peek()), []);
  const host = await page.evaluate(() => {
    const h = document.documentElement.lastElementChild;
    return { tag: h.localName, open: h.shadowRoot !== null };
  });
  assert.deepEqual(host, { tag: "div", open: false }, "a plain div, which can never be a custom element");
  await page.close();
});

test("page zoom cannot shrink our menu or move it away from its field", async () => {
  const page = await open("https://login.example/zoomed.html");
  const { rows } = await openMenuAt(page, "#user");
  const field = await page.locator("#user").boundingBox();
  const [menu] = await shown(page, "menu");
  assert.ok(Math.abs(menu.box.width - 296) < 2, `menu drawn at full size, was ${menu.box.width}px wide`);
  assert.ok(menu.box.y > field.y + field.height && menu.box.y < field.y + field.height + 12, "menu right under its field");
  await humanClick(page, rows[0].box);
  await waitValue(page, "#pass", github.password);
  await page.close();
});

test("a frame its parent zoomed down cannot be filled from our tiny menu in it", async () => {
  const page = await open("https://evil.example/zoom-frame.html");
  const frame = await until(() => page.frames().find((f) => f.url() === "https://login.example/plain.html"), 6000, "frame");
  const rowsIn = async () => {
    await frame.focus("#user");
    await page.keyboard.press("ArrowDown");
    return until(async () => {
      const rows = await shown(page, "row", frame);
      return rows.length ? rows : null;
    }, 6000, "rows");
  };
  // Boxes from DevTools are in the frame's own pixels; on the page they are scaled by the zoom.
  const owner = await (await frame.frameElement()).boundingBox();
  const r = (await rowsIn())[0].box;
  const before = fills();
  await humanClick(page, { x: owner.x + r.x * 0.3, y: owner.y + r.y * 0.3, width: r.width * 0.3, height: r.height * 0.3 });
  await assertNotFilled(page, frame);
  assert.equal(fills(), before, "no password even left the app");

  // The same frame at its real size works.
  await page.keyboard.press("Escape");
  await page.evaluate(() => (document.getElementById("victim").style.zoom = "1"));
  await sleep(300);
  await humanClick(page, (await rowsIn())[0].box);
  await waitValue(frame, "#pass", github.password);
  await page.close();
});

test("window.find cannot test guesses against what our menu shows", async () => {
  const page = await open("https://login.example/plain.html");
  const { rows } = await openMenuAt(page, "#user");
  assert.match(rows[0].text, /GitHub jubarte/, "the menu does show it");
  const found = await page.evaluate(() => ["jubarte", "me@work.example", "GitHub work", "Open Obskure", "login.example"].map((s) => window.find(s)));
  assert.deepEqual(found, [false, false, false, false, false]);
  await page.close();
});

test("content scripts, which live in the page's process, cannot read the pairing key", async () => {
  const page = await open("https://login.example/plain.html");
  await moonOf(page, "#user");
  const cdp = await b.context.newCDPSession(page);
  const worlds = [];
  cdp.on("Runtime.executionContextCreated", (e) => worlds.push(e.context));
  await cdp.send("Runtime.enable");
  const ours = await until(() => worlds.find((c) => c.auxData?.type === "isolated" && c.origin === `chrome-extension://${EXT_ID}`), 3000, "our content script world");
  const r = await cdp.send("Runtime.evaluate", {
    contextId: ours.id,
    awaitPromise: true,
    returnByValue: true,
    expression: "chrome.storage.local.get('pairing').then((v) => JSON.stringify(v), (e) => 'refused: ' + e.message)",
  });
  assert.match(r.result.value, /^refused/);
  await cdp.detach();
  await page.close();
});
