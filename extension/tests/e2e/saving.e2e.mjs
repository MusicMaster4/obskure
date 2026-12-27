// Automatic saving: the app decides, the extension follows. "Saved" with
// "Undo" for new logins, a question for updates it cannot be sure of, and
// nothing at all for logins that failed.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { barAfter, barGone, barOn, button, humanClick, ITEMS, launch, pick, savedOn, signupBarOn, sleep, until, valueOf, waitValue } from "./support.mjs";

const EMAIL = "me@moon.example";
const { github } = ITEMS;
let b;

before(async () => {
  b = await launch({
    config: { defaultEmail: EMAIL },
    extraPages: {
      // A signup that ends on a login form: it may have worked, or not.
      "/join-then-login.html":
        '<!doctype html><title>Create account</title><link rel="stylesheet" href="/style.css"><form action="/plain.html" method="post"><h1>Create account</h1>' +
        '<label for="e">Email</label><input id="e" type="email" name="email"><label for="p1">Password</label><input id="p1" type="password" name="p1" autocomplete="new-password">' +
        '<label for="p2">Confirm password</label><input id="p2" type="password" name="p2" autocomplete="new-password"><button type="submit">Sign up</button></form>',
    },
  });
});
after(() => b?.close());

async function open(url) {
  const page = await b.context.newPage();
  await page.goto(url);
  return page;
}

const saves = (username) => b.requests("save").filter((r) => r.username === username);
const checks = (username) => b.requests("check").filter((r) => r.username === username);

async function login(page, username, password) {
  await page.fill("#u", username);
  // Next time the saved login fills by itself; the person types over it.
  await page.fill("#p", "");
  await page.click("#p");
  await page.keyboard.type(password);
  await page.keyboard.press("Enter");
}

test("signing up with the bar: saved at once, 'Saved' says so, and Undo takes it back", async () => {
  const page = await open("https://save-join.test/sites/github-signup.html");
  await signupBarOn(page);
  await humanClick(page, (await button(page, "Use default email")).box);
  const password = await until(async () => (await valueOf(page, "#password")) || null, 6000, "password");
  await page.click("#login");
  await page.keyboard.type("moonfan");
  await Promise.all([page.waitForURL("**/github-welcome.html"), page.click("button[type=submit]")]);
  const bar = await savedOn(page);
  assert.equal(bar.text, "Saved me@moon.example Undo");
  const [req] = saves(EMAIL);
  assert.equal(req.auto, true);
  assert.equal(req.password, password);
  assert.equal(req.url, "https://save-join.test/sites/github-signup.html");
  await humanClick(page, (await button(page, "Undo")).box);
  const undo = await until(() => b.requests("undo")[0], 4000, "undo request");
  assert.equal(undo.id, "new1");
  await barGone(page);
  await page.close();
});

test("a changed password the person typed is a question, even with automatic saving on", async () => {
  const page = await open("https://login.example/plain.html");
  await page.fill("#user", github.username);
  await page.fill("#pass", "typed-Change-5");
  await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
  const bar = await barOn(page);
  assert.match(bar.text, /^Update password\?/);
  assert.equal(saves(github.username).length, 0);
  await page.close();
});

test("a password Obskure generated for the site replaces the old one without asking", async () => {
  const page = await open("https://login.example/change.html");
  await pick(page, "#cur", "jubarte");
  await waitValue(page, "#cur", github.password);
  await pick(page, "#n1", "Strong password");
  const fresh = await until(async () => (await valueOf(page, "#n1")) || null, 6000, "new password");
  await page.click("button[type=submit]");
  const bar = await savedOn(page);
  assert.match(bar.text, /^Saved jubarte/);
  const req = saves(github.username).find((r) => r.password === fresh);
  assert.equal(req.id, github.id);
  assert.equal(req.auto, true);
  await page.close();
});

test("a signup that ends on a login form is a question: it may not have worked", async () => {
  const page = await open("https://unsure-save.test/join-then-login.html");
  await page.fill("#e", "unsure@x.example");
  await page.fill("#p1", "Unsure-Pass-1");
  await page.fill("#p2", "Unsure-Pass-1");
  await Promise.all([page.waitForURL("**/plain.html"), page.click("button[type=submit]")]);
  const bar = await barOn(page);
  assert.match(bar.text, /^Save login\? unsure@x\.example/);
  assert.equal(saves("unsure@x.example").length, 0);
  await page.close();
});

test("failed logins are never saved: the same page back with an error, an error in place, the form drawn again", async () => {
  const forum = await open("https://fail-forum.test/sites/forum-login.html");
  await forum.fill("#l-user", "forum-typo");
  await forum.fill("#l-pass", "wrong-Pass-1");
  await Promise.all([forum.waitForURL("**/forum-login.html?failed=1"), forum.click("button[type=submit]")]);
  const spaError = await open("https://fail-error.test/sites/spa-login.html?mode=error");
  await login(spaError, "spa-error@x.example", "wrong-Pass-2");
  const spaAgain = await open("https://fail-again.test/sites/spa-login.html?mode=again");
  await login(spaAgain, "spa-again@x.example", "wrong-Pass-3");
  await sleep(3500);
  for (const name of ["forum-typo", "spa-error@x.example", "spa-again@x.example"]) {
    assert.equal(saves(name).length, 0, name);
    assert.equal(checks(name).length, 0, `${name}: not even asked about`);
  }
  for (const p of [forum, spaError, spaAgain]) {
    assert.equal(await barAfter(p, 0), false);
    await p.close();
  }
});

test("wrong the first time, right the second: only the right password is saved", async () => {
  const page = await open("https://fail-once.test/sites/spa-login.html?mode=once");
  await login(page, "once@x.example", "Wrong-Pass-1");
  await sleep(1700);
  await page.fill("#p", "");
  await page.click("#p");
  await page.keyboard.type("Right-Pass-2");
  await page.keyboard.press("Enter");
  await page.locator("#done").waitFor();
  await savedOn(page);
  assert.deepEqual(saves("once@x.example").map((r) => r.password), ["Right-Pass-2"]);
  await page.close();
});

test("one automatic save per page load: a second login in the same page is a question", async () => {
  const page = await open("https://one-save.test/sites/spa-login.html?mode=ok");
  await login(page, "first@x.example", "First-Pass-1");
  await savedOn(page);
  await page.click("#switch");
  await login(page, "second@x.example", "Second-Pass-2");
  const bar = await barOn(page);
  assert.match(bar.text, /^Save login\? second@x\.example/);
  assert.equal(saves("second@x.example").length, 0);
  await page.close();
});

test("a login saved automatically a moment ago takes its corrected password without asking", async () => {
  b.setConfig({ store: true });
  try {
    const page = await open("https://typo-save.test/sites/spa-login.html?mode=ok");
    await login(page, "typo@x.example", "Frist-Pass-1");
    await savedOn(page);
    await page.goto("https://typo-save.test/sites/spa-login.html?mode=ok");
    await login(page, "typo@x.example", "First-Pass-1");
    // The first "Saved" follows to the new page for the time it has left; wait for the second save itself.
    await until(() => saves("typo@x.example").length === 2, 6000, "the second save");
    await savedOn(page);
    const [first, second] = saves("typo@x.example");
    assert.equal(first.id, undefined, "a new login first");
    assert.match(second.id, /^new\d+$/, "then an update of that same item");
    assert.equal(second.password, "First-Pass-1");
    assert.equal(second.auto, true);
    await page.close();
  } finally {
    b.setConfig({ store: false });
  }
});

test("when the app's rules no longer hold at save time, it asks instead", async () => {
  b.setConfig({ refuseAuto: true });
  try {
    const page = await open("https://busy-save.test/sites/spa-login.html?mode=ok");
    await login(page, "busy@x.example", "Busy-Pass-1");
    const bar = await barOn(page);
    assert.match(bar.text, /^Save login\?/);
    assert.deepEqual(saves("busy@x.example").map((r) => r.auto), [true], "tried once, refused");
    await humanClick(page, (await button(page, "Save")).box);
    await until(() => saves("busy@x.example").length === 2, 4000, "the save the person asked for");
    assert.equal(saves("busy@x.example")[1].auto, undefined);
    await page.close();
  } finally {
    b.setConfig({ refuseAuto: false });
  }
});

test("after ten automatic saves in ten minutes, it asks", async () => {
  const file = join(b.fake, "vault.json");
  const keep = readFileSync(file, "utf8");
  const v = JSON.parse(keep);
  v.autoSaves = [...v.autoSaves, ...Array.from({ length: 10 }, (_, i) => ({ id: `burst${i}`, at: Date.now(), conn: "other", fresh: true, prev: null }))];
  writeFileSync(file, JSON.stringify(v));
  try {
    const page = await open("https://cap-save.test/sites/spa-login.html?mode=ok");
    await login(page, "cap@x.example", "Cap-Pass-1");
    const bar = await barOn(page);
    assert.match(bar.text, /^Save login\?/);
    assert.equal(saves("cap@x.example").length, 0);
    assert.equal(checks("cap@x.example")[0] !== undefined, true);
    await page.close();
  } finally {
    writeFileSync(file, keep);
  }
});

test("an app from before automatic saving: generating still works, and saving asks", async () => {
  b.setConfig({ legacy: true });
  try {
    const page = await open("https://legacy-save.test/signup.html");
    await pick(page, "#s1", "Strong password");
    const password = await until(async () => (await valueOf(page, "#s1")) || null, 6000, "generated password");
    assert.equal(await valueOf(page, "#s2"), password);
    const gens = b.requests("generate").slice(-2);
    assert.equal(gens[0].url, "https://legacy-save.test/signup.html", "asked with the site first");
    assert.equal(gens[1].url, undefined, "then the way an older app understands");
    await page.fill("#email", "legacy@x.example");
    await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
    const bar = await barOn(page);
    assert.match(bar.text, /^Save login\? legacy@x\.example/);
    await humanClick(page, (await button(page, "Save")).box);
    const req = await until(() => saves("legacy@x.example")[0], 4000, "save");
    assert.equal("auto" in req, false);
    await page.close();
  } finally {
    b.setConfig({ legacy: false });
  }
});
