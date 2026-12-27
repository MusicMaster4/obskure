// Signing up with an address of one's own: the strong password offered under
// what was typed, the address list on an empty email field, and the shortcut.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { EXT_ID, barAfter, barGone, humanClick, ITEMS, launch, pressShortcut, rowsOn, shown, signupBarOn, sleep, until, valueOf, waitValue } from "./support.mjs";

const EMAIL = "me@moon.example";
let b;

before(async () => {
  b = await launch({ config: { defaultEmail: EMAIL, emails: ["work@moon.example", "old@moon.example"] } });
});
after(() => b?.close());

async function open(url) {
  const page = await b.context.newPage();
  await page.goto(url);
  return page;
}

const overlaps = (a, r) => a.x < r.x + r.width && a.x + a.width > r.x && a.y < r.y + r.height && a.y + a.height > r.y;
const noRows = async (page, ms = 1200) => {
  await sleep(ms);
  return (await shown(page, "row")).length === 0;
};

test("a typed address: the offer shows under the password, never over the field or its focus", async () => {
  const page = await open("https://typed-offer.test/sites/amazon-register.html");
  await signupBarOn(page);
  await page.click("#ap_email");
  await page.keyboard.type("mine@else.example");
  await barGone(page);
  const rows = await rowsOn(page);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].text, "Strong password mine@else.example");
  assert.ok(!overlaps(rows[0].box, await page.locator("#ap_email").boundingBox()), "the field being typed in stays in view");
  assert.equal(await page.evaluate(() => document.activeElement.id), "ap_email", "the focus stays where the person is");
  assert.equal(await valueOf(page, "#ap_password"), "", "offered, never filled by itself");
  await humanClick(page, rows[0].box);
  const password = await until(async () => (await valueOf(page, "#ap_password")) || null, 6000, "password");
  assert.match(password, /^Gen-/);
  assert.equal(await valueOf(page, "#ap_password_check"), password);
  assert.equal(await valueOf(page, "#ap_email"), "mine@else.example");
  await page.close();
});

test("keyboard: arrow down into the offer, Enter fills; typing more closes it", async () => {
  const page = await open("https://keys-offer.test/sites/amazon-register.html");
  await page.click("#ap_email");
  await page.keyboard.type("me@else.example");
  await rowsOn(page);
  await page.keyboard.type("m");
  assert.equal((await shown(page, "row")).length, 0, "typing closes it at once");
  const rows = await rowsOn(page);
  assert.equal(rows[0].text, "Strong password me@else.examplem");
  // A person takes a moment; a key pressed before the offer settles does nothing.
  await sleep(600);
  await page.keyboard.press("ArrowDown");
  await sleep(150);
  await page.keyboard.press("Enter");
  await until(async () => /^Gen-/.test(await valueOf(page, "#ap_password")), 6000, "password");
  await page.close();
});

test("a username of three characters or more, after a pause", async () => {
  const page = await open("https://name-offer.test/sites/forum-register.html");
  await page.click("#r-user");
  await page.keyboard.type("moonfan");
  const rows = await rowsOn(page);
  assert.equal(rows[0].text, "Strong password moonfan");
  await page.close();
});

test("focusing an empty new password offers it; Esc waves it away for that field", async () => {
  const page = await open("https://focus-offer.test/sites/github-signup.html");
  await page.click("#password");
  const rows = await rowsOn(page);
  assert.equal(rows[0].text, "Strong password 20 characters");
  await page.keyboard.press("Escape");
  assert.equal((await shown(page, "row")).length, 0);
  assert.equal(await page.evaluate(() => document.activeElement.id), "password");
  await page.click("#login");
  await page.click("#password");
  assert.ok(await noRows(page), "not again for a field the person waved it away from");
  await page.close();
});

test("the address list on an empty email field of a signup: an address and a strong password", async () => {
  const page = await open("https://list-offer.test/sites/github-signup.html");
  await page.click("#email");
  const rows = await rowsOn(page);
  assert.deepEqual(rows.map((r) => r.text), ["M me@moon.example Default", "W work@moon.example", "O old@moon.example"]);
  await humanClick(page, rows[1].box);
  await waitValue(page, "#email", "work@moon.example");
  await until(async () => /^Gen-/.test(await valueOf(page, "#password")), 6000, "password");
  await page.close();
});

test("typing makes the address list go away", async () => {
  const page = await open("https://gone-offer.test/sites/github-signup.html");
  await page.click("#email");
  await rowsOn(page);
  await page.keyboard.type("x");
  assert.equal((await shown(page, "row")).length, 0);
  await page.close();
});

test("on a login form with nothing saved the list fills the address only; with logins saved there is no list", async () => {
  const page = await open("https://nothing-saved.test/sites/spa-login.html");
  await page.click("#u");
  const rows = await rowsOn(page);
  await humanClick(page, rows[0].box);
  await waitValue(page, "#u", EMAIL);
  await sleep(300);
  assert.equal(await valueOf(page, "#p"), "", "never a new password into a login form");

  await page.goto("https://login.example/sites/spa-login.html");
  await page.click("#u");
  assert.ok(await noRows(page));
  await page.close();
});

test("a page with a login and a signup form: no bar, but the signup form still gets its offer", async () => {
  const page = await open("https://both-offer.test/sites/shop-account.html");
  assert.equal(await barAfter(page), false);
  await page.click("#reg-email");
  const list = await rowsOn(page);
  await page.keyboard.type("me@shop.example");
  await until(async () => (await shown(page, "row")).length === 0 || (await shown(page, "row"))[0].text !== list[0].text, 4000, "list to close");
  const rows = await rowsOn(page);
  assert.equal(rows[0].text, "Strong password me@shop.example");
  await humanClick(page, rows[0].box);
  const password = await until(async () => (await valueOf(page, "#reg-pass")) || null, 6000, "password");
  assert.equal(await valueOf(page, "#reg-pass2"), password);
  assert.equal(await valueOf(page, "#login-pass"), "", "the login form is left alone");
  await page.close();
});

test("changing the password in account settings offers a strong one when the new field is focused", async () => {
  const page = await open("https://settings-offer.test/sites/github-settings.html");
  await page.click("#user_new_password");
  const rows = await rowsOn(page);
  assert.match(rows[0].text, /^Strong password/);
  await humanClick(page, rows[0].box);
  const password = await until(async () => (await valueOf(page, "#user_new_password")) || null, 6000, "password");
  assert.equal(await valueOf(page, "#user_confirm_new_password"), password);
  assert.equal(await valueOf(page, "#user_old_password"), "");
  await page.close();
});

test("shortcut on a signup form: the default email when nothing is typed, else what is typed, and a strong password", async () => {
  const page = await open("https://key-join.test/sites/amazon-register.html");
  await signupBarOn(page);
  await pressShortcut(b, page);
  await waitValue(page, "#ap_email", EMAIL);
  assert.match(await valueOf(page, "#ap_password"), /^Gen-/);
  await barGone(page);

  await page.goto("https://key-typed.test/sites/github-signup.html");
  await page.click("#email");
  await page.keyboard.type("typed@else.example");
  await pressShortcut(b, page);
  await until(async () => /^Gen-/.test(await valueOf(page, "#password")), 6000, "password");
  assert.equal(await valueOf(page, "#email"), "typed@else.example");
  await page.close();
});

test("shortcut on a login form: the one exact match fills, more than one opens the menu", async () => {
  const page = await open("https://auth.test/frame-login.html");
  await waitValue(page, "#p", ITEMS.frame.password);
  await page.fill("#u", "");
  await page.fill("#p", "");
  await pressShortcut(b, page);
  await waitValue(page, "#p", ITEMS.frame.password);
  assert.equal(await valueOf(page, "#u"), ITEMS.frame.username);

  await page.goto("https://login.example/plain.html");
  await sleep(600);
  await pressShortcut(b, page);
  const rows = await rowsOn(page);
  assert.equal(rows.length, 2);
  assert.equal(await valueOf(page, "#pass"), "");
  await page.close();
});

test("shortcut: same visibility rules as the popup, a form nobody can see is never filled", async () => {
  const page = await open("https://auth.test/hidden.html?how=opacity");
  await sleep(600);
  const before = b.requests("fill").length;
  await pressShortcut(b, page);
  await sleep(1000);
  assert.equal(await valueOf(page, "#user"), "");
  assert.equal(await valueOf(page, "#pass"), "");
  assert.equal(b.requests("fill").length, before);
  await page.close();
});

test("the shortcut is declared, and the bar shows it in small keys once Chrome has it", async () => {
  const all = await b.sw.evaluate(() => chrome.commands.getAll());
  const fill = all.find((c) => c.name === "fill");
  assert.equal(fill.description, "Fill a login, or sign up with a strong password");
  const manifest = await b.sw.evaluate(() => chrome.runtime.getManifest().commands.fill.suggested_key);
  assert.deepEqual(manifest, { default: "Ctrl+Shift+L", mac: "Command+Shift+L" });
  // Chrome leaves a suggested key unassigned for an extension loaded from the command line; assign it as the owner would.
  const ext = await b.context.newPage();
  await ext.goto("chrome://extensions/shortcuts");
  await ext.evaluate(
    (id) => new Promise((res) => chrome.developerPrivate.updateExtensionCommand({ extensionId: id, commandName: "fill", keybinding: "Ctrl+Shift+L" }, res)),
    EXT_ID,
  );
  await ext.close();
  const page = await open("https://chips-join.test/sites/amazon-register.html");
  const bar = await signupBarOn(page);
  assert.match(bar.text, /me@moon\.example Ctrl Shift L Use default email/);
  await page.close();
});
