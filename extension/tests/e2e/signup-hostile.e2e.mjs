// A hostile page against the default email bar and automatic saving: it must
// not learn the address, click the bar for the person, bring it back again
// and again, or get a login it made up saved.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { barAfter, barGone, button, humanClick, launch, rowsOn, savedOn, shown, signupBarOn, sleep, until, valueOf, waitValue } from "./support.mjs";

const EMAIL = "me@moon.example";
let b;

before(async () => {
  b = await launch({ config: { defaultEmail: EMAIL, emails: ["work@moon.example"] } });
});
after(() => b?.close());

async function open(host) {
  const page = await b.context.newPage();
  await page.goto(`https://${host}/hostile-signup.html`);
  return page;
}

const forHost = (op, host) => b.requests(op).filter((r) => r.url && new URL(r.url).host === host);

async function assertNothingFilled(page, host) {
  await sleep(700);
  assert.equal(await valueOf(page, "#email"), "");
  assert.equal(await valueOf(page, "#pw"), "");
  assert.equal(forHost("generate", host).length, 0, "no password was even made");
}

test("the page can tell something of ours is there, but cannot read or find the address", async () => {
  const page = await open("peek-hostile.test");
  await signupBarOn(page);
  const seen = await page.evaluate((guess) => window.attacks.peek(guess), EMAIL);
  assert.equal(seen.host, true);
  assert.equal(seen.shadow, true, "closed shadow root");
  for (const s of [seen.text, seen.html]) assert.doesNotMatch(s, /moon\.example|Use default email/);
  assert.equal(seen.found, false, "window.find cannot test a guess against the bar");
  assert.deepEqual(seen.values, ["", "", ""]);
  await page.close();
});

test("the bar's size says nothing about the address", async () => {
  const page = await open("size-hostile.test");
  const short = await signupBarOn(page);
  b.setConfig({ defaultEmail: "a.much.longer.address.than.usual@subdomain.of.a.long.example" });
  try {
    const other = await open("size2-hostile.test");
    const long = await signupBarOn(other);
    assert.match(long.text, /a\.much\.longer/);
    assert.deepEqual([long.box.width, long.box.height], [short.box.width, short.box.height]);
    await other.close();
  } finally {
    b.setConfig({ defaultEmail: EMAIL });
  }
  await page.close();
});

test("a click on the bar made transparent does nothing", async () => {
  const host = "fade-hostile.test";
  const page = await open(host);
  await signupBarOn(page);
  const use = await button(page, "Use default email");
  await page.evaluate(() => window.attacks.fadeHost());
  await humanClick(page, use.box);
  await assertNothingFilled(page, host);
  await page.evaluate(() => window.attacks.stopFading());
  await sleep(1100);
  await humanClick(page, use.box);
  await waitValue(page, "#email", EMAIL);
  await page.close();
});

test("a decoy drawn over the bar blocks the click until it goes away", async () => {
  const host = "decoy-hostile.test";
  const page = await open(host);
  await signupBarOn(page);
  const use = await button(page, "Use default email");
  await page.evaluate(() => window.attacks.cover());
  await humanClick(page, use.box);
  await assertNothingFilled(page, host);
  await page.evaluate(() => window.attacks.uncover());
  await sleep(700);
  await humanClick(page, use.box);
  await waitValue(page, "#email", EMAIL);
  await page.close();
});

test("clicks and keys made by script do nothing, and open no address list", async () => {
  const host = "script-hostile.test";
  const page = await open(host);
  await signupBarOn(page);
  const use = await button(page, "Use default email");
  const asked = forHost("emails", host).length;
  await page.evaluate(([x, y]) => window.attacks.synthetic(x, y), [use.box.x + use.box.width / 2, use.box.y + use.box.height / 2]);
  await assertNothingFilled(page, host);
  assert.equal(await barAfter(page, 0), true, "still there for the person");
  await page.evaluate(() => window.attacks.poke());
  await sleep(800);
  assert.equal((await shown(page, "row")).length, 0);
  assert.equal(forHost("emails", host).length, asked, "the address was not even asked for");
  await page.close();
});

test("redrawing the form and moving to new addresses cannot bring the bar back", async () => {
  const host = "redraw-hostile.test";
  const page = await open(host);
  await signupBarOn(page);
  await page.keyboard.press("Escape");
  await barGone(page);
  await page.evaluate(() => window.attacks.redraw(5));
  assert.equal(await barAfter(page, 2800), false);
  assert.equal(forHost("emails", host).length, 1, "asked once for this page");
  await page.close();
});

test("a login the page made up, values set by script, is never saved", async () => {
  const host = "fake-hostile.test";
  const page = await open(host);
  await Promise.all([page.waitForURL("**/welcome.html"), page.evaluate(() => window.attacks.fakeSignup("planted@evil.example", "Planted-Pass-1"))]);
  await sleep(2500);
  assert.equal(b.requests("check").filter((r) => r.username === "planted@evil.example").length, 0);
  assert.equal(forHost("save", host).length, 0);
  await page.close();
});

test("a password the page swapped in after the person typed is not saved", async () => {
  const host = "swap-hostile.test";
  const page = await open(host);
  await page.click("#email");
  await page.keyboard.type("person@else.example");
  await page.click("#pw");
  await page.keyboard.type("Person-Pass-1");
  await page.click("#pw2");
  await page.keyboard.type("Person-Pass-1");
  await page.evaluate(() => window.attacks.swapPassword("Page-Chosen-2"));
  await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
  await sleep(2500);
  assert.equal(forHost("save", host).length, 0);
  assert.equal(forHost("check", host).length, 0);
  assert.equal(await barAfter(page, 0), false);
  await page.close();
});

test("the address list and the offer are drawn only for fields a person can see", async () => {
  const page = await open("hidden-hostile.test");
  await signupBarOn(page);
  await page.addStyleTag({ content: "#f { opacity: 0.02 }" });
  await page.click("#email", { force: true });
  await sleep(900);
  assert.equal((await shown(page, "row")).length, 0);
  await page.click("#pw", { force: true });
  await sleep(900);
  assert.equal((await shown(page, "row")).length, 0);
  await page.close();
});

test("after the person's own click, the list works on the same page", async () => {
  const page = await open("list-hostile.test");
  await page.click("#email");
  const rows = await rowsOn(page);
  assert.equal(rows.length, 2);
  await humanClick(page, rows[0].box);
  await waitValue(page, "#email", EMAIL);
  await until(async () => /^Gen-/.test(await valueOf(page, "#pw")), 6000, "password");
  await page.close();
});

test("the same signup typed by the person is saved, so the two above prove something", async () => {
  const host = "typed-hostile.test";
  const page = await open(host);
  await page.click("#email");
  await page.keyboard.type("person@else.example");
  await page.click("#pw");
  await page.keyboard.type("Person-Pass-1");
  await page.click("#pw2");
  await page.keyboard.type("Person-Pass-1");
  await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
  const bar = await savedOn(page);
  assert.equal(bar.text, "Saved person@else.example Undo");
  assert.equal(forHost("save", host)[0].password, "Person-Pass-1");
  await page.close();
});
