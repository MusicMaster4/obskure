// Signup and change-password forms get a generated password, code fields
// get the one-time code, and a successful submit saves a new login (or asks,
// with automatic saving off) and offers to update a changed password.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { barOn, humanClick, ITEMS, launch, openMenuAt, pick, savedOn, shown, until, valueOf, waitValue } from "./support.mjs";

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

test("signup in Portuguese: a generated password goes into both fields", async () => {
  const page = await open("https://login.example/signup.html");
  const { rows } = await openMenuAt(page, "#s1");
  assert.ok(rows.some((r) => r.text.includes("Strong password")));
  await pick(page, "#s1", "Strong password");
  const password = await until(async () => (await valueOf(page, "#s1")) || null, 6000, "generated password");
  assert.match(password, /^Gen-x+$/);
  assert.equal(await valueOf(page, "#s2"), password);
  assert.equal(await valueOf(page, "#email"), "", "a signup email is never filled with a saved login");
  await page.close();
});

test("change password: current from the vault, new ones generated", async () => {
  const page = await open("https://login.example/change.html");
  await pick(page, "#cur", "jubarte");
  await waitValue(page, "#cur", github.password);
  assert.equal(await valueOf(page, "#n1"), "");
  await pick(page, "#n1", "Strong password");
  const password = await until(async () => (await valueOf(page, "#n1")) || null, 6000, "new password");
  assert.equal(await valueOf(page, "#n2"), password);
  assert.notEqual(password, github.password);
  await page.close();
});

test("one-time code field", async () => {
  const page = await open("https://login.example/otp.html");
  const { rows } = await openMenuAt(page, "#code");
  assert.equal(rows.length, 1, "only logins with a code are offered");
  await humanClick(page, rows[0].box);
  await waitValue(page, "#code", github.otp);
  await page.close();
});

test("one box per digit, in Spanish", async () => {
  const page = await open("https://login.example/otp-boxes.html");
  await pick(page, "input >> nth=5", "GitHub");
  await until(async () => (await page.$$eval("input", (els) => els.map((e) => e.value).join(""))) === github.otp, 6000, "digits");
  await page.close();
});

test("a new login is saved after the page that follows, and says so", async () => {
  const page = await open("https://login.example/dark.html");
  await page.fill("#user", "auto@mail.example");
  await page.fill("#pass", "Auto-Pass!word9");
  await Promise.all([page.waitForURL("**/welcome-dark.html"), page.click("button[type=submit]")]);
  const bar = await savedOn(page);
  assert.match(bar.text, /Saved auto@mail\.example Undo/);
  assert.doesNotMatch(bar.text, /Auto-Pass/, "the bar never shows the password");
  const req = b.requests("save").find((r) => r.username === "auto@mail.example");
  assert.equal(req.auto, true);
  assert.equal(req.password, "Auto-Pass!word9");
  assert.equal(req.url, "https://login.example/dark.html");
  await page.close();
});

test("with automatic saving off, a new login is offered for saving after the page that follows", async () => {
  b.setConfig({ autoSave: false });
  const page = await open("https://login.example/dark.html");
  await page.fill("#user", "new@mail.example");
  await page.fill("#pass", "n3w-Pass!word");
  await Promise.all([page.waitForURL("**/welcome-dark.html"), page.click("button[type=submit]")]);
  const bar = await barOn(page);
  assert.match(bar.text, /Save login\?/);
  assert.match(bar.text, /new@mail\.example/);
  assert.doesNotMatch(bar.text, /n3w-Pass/, "the bar never shows the password");
  const save = (await shown(page, "btn")).find((x) => x.text === "Save");
  await humanClick(page, save.box);
  const req = await until(() => b.requests("save").find((r) => r.username === "new@mail.example"), 6000, "save request");
  assert.equal(req.password, "n3w-Pass!word");
  assert.equal(req.url, "https://login.example/dark.html");
  assert.equal(req.id, undefined);
  assert.equal(req.auto, undefined, "asked, so not an automatic save");
  await until(async () => (await shown(page, "bar")).length === 0, 4000, "bar to close");
  await page.close();
});

test("a changed password for a saved login is offered as an update", async () => {
  const page = await open("https://login.example/plain.html");
  await page.fill("#user", github.username);
  await page.fill("#pass", "changed-Pass-77");
  await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
  const bar = await barOn(page);
  assert.match(bar.text, /Update password\?/);
  const update = (await shown(page, "btn")).find((x) => x.text === "Update");
  await humanClick(page, update.box);
  const req = await until(() => b.requests("save").find((r) => r.id === github.id), 6000, "update request");
  assert.equal(req.password, "changed-Pass-77");
  await page.close();
});

test("Not now dismisses without saving, and the same password is not offered", async () => {
  const before = b.requests("save").length;
  const page = await open("https://login.example/plain.html");
  await page.fill("#user", "someone");
  await page.fill("#pass", "some-Pass-1");
  await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
  await barOn(page);
  const later = (await shown(page, "btn")).find((x) => x.text === "Not now");
  await humanClick(page, later.box);
  await until(async () => (await shown(page, "bar")).length === 0, 4000, "bar to close");

  await page.goto("https://login.example/plain.html");
  await page.fill("#user", github.username);
  await page.fill("#pass", github.password);
  await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
  await new Promise((r) => setTimeout(r, 1500));
  assert.equal((await shown(page, "bar")).length, 0);
  assert.equal(b.requests("save").length, before);
  await page.close();
});
