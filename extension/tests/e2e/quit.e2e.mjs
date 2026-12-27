// The owner quits the app from the tray. Every connection would start it
// again, so the extension waits for a click of theirs: a moon, the popup or
// the shortcut. Pages with login forms do not count.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { EXT_ID, ITEMS, launch, moonOf, pressShortcut, rowsOn, sleep, until } from "./support.mjs";

let b;

before(async () => {
  b = await launch();
});
after(() => b?.close());

const starts = () => b.log().filter((e) => e.dir === "start").length;
const sessions = () => b.log().filter((e) => e.dir === "out" && e.frame?.t === "session").length;

const quits = () => b.log().filter((e) => e.dir === "out" && e.frame?.t === "quit").length;

async function quit() {
  const had = quits();
  b.setConfig({ quit: Date.now() });
  await until(() => quits() > had, 6000, "the app to say it quits");
  await sleep(300);
}

/** Pages with forms come and go; none of them may start the app. */
async function staysQuit(ms = 3000) {
  const before = starts();
  const pages = await Promise.all(["https://login.example/plain.html", "https://auth.test/frame-login.html"].map(async (url) => {
    const p = await b.context.newPage();
    await p.goto(url);
    return p;
  }));
  await sleep(ms);
  assert.equal(starts(), before, "nothing started the app");
  return pages;
}

test("after the app quits, pages do not start it again, and a click on a moon does; the menu waits for it", async () => {
  await quit();
  const [page, other] = await staysQuit();
  await other.close();
  const had = sessions();
  const moon = await moonOf(page, "#user");
  await page.mouse.click(moon.box.x + moon.box.width / 2, moon.box.y + moon.box.height / 2);
  await until(() => sessions() > had, 10000, "a new session");
  const rows = await rowsOn(page);
  assert.ok(rows.some((r) => r.text.includes(ITEMS.github.username)), "the menu stays open and shows the logins once the app answers");
  await page.close();
});

test("the popup starts it again", async () => {
  await quit();
  for (const p of await staysQuit(2000)) await p.close();
  const had = sessions();
  const popup = await b.context.newPage();
  await popup.goto(`chrome-extension://${EXT_ID}/popup.html`);
  await until(() => sessions() > had, 10000, "a new session");
  await popup.close();
});

test("the shortcut starts it again, and a quit while locked is still a quit", async () => {
  b.setConfig({ locked: true });
  await until(() => b.log().some((e) => e.dir === "out" && e.frame?.t === "locked"), 6000, "locked");
  await quit();
  b.setConfig({ locked: false });
  const pages = await staysQuit(2000);
  const had = starts();
  await pressShortcut(b, pages[0]);
  await until(() => starts() > had, 10000, "the app started");
  for (const p of pages) await p.close();
});
