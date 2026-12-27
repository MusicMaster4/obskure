// Part B of real.mjs: what gets saved, and when Obskure asks. A login typed by hand on a
// new site is saved without asking and taken back with Undo; a failed login is never
// saved; a changed password typed by hand is a question; one Obskure generated for the
// site replaces the old one without asking, which stays in history; with automatic saving
// off, a new login is a question. Then a one-time code, and a restart of everything.
import { barAfter, barOn, button, humanClick, openMenuAt, pick, savedOn, sleep, until, valueOf, waitValue } from "../../../../extension/tests/e2e/support.mjs";
import { kill, startApp, windowState } from "../lib/app.mjs";
import { openChromium } from "../lib/chrome.mjs";
import { codeAt } from "../lib/totp.mjs";
import { expect, seen, toast, unlock } from "../lib/vault.mjs";
import { clickBar, find, history, openSettings, revealed, submit, switchState } from "./stack.mjs";
import { join } from "node:path";

const PERIOD = 30_000;
/// The codes an authenticator shows around now, for a check that may straddle a step.
const codesNow = (secret) => [-1, 0, 1].map((d) => codeAt(secret, Math.floor(Date.now() / PERIOD) + d));

async function typeLogin(page, user, password) {
  await page.fill("#u", user);
  await page.fill("#p", password);
  await page.click("[type=submit]");
}

export async function saving(s, step) {
  const { chrome, vault } = s;
  let page = s.app.page;

  step("a login typed on a new site: saved without asking, Undo takes it back");
  const news = await chrome.open("https://news.example/sites/spa-login.html?mode=ok");
  await typeLogin(news, "ada@news.example", "Hand-Typed-Pass-7");
  const saved = await savedOn(news);
  expect(saved.text === "Saved ada@news.example Undo", `Saved with Undo: ${saved.text}`);
  await find(page, "news.example");
  await humanClick(news, (await button(news, "Undo")).box);
  await seen(page.getByText("Nothing here yet"), "the login gone from the app");
  await news.close();

  step("a failed login is not saved");
  const fail = await chrome.open("https://fail.example/sites/spa-login.html?mode=error");
  await typeLogin(fail, "ada@fail.example", "Wrong-Pass-1");
  await seen(fail.getByText("Incorrect email or password."), "the page says no");
  expect(!(await barAfter(fail, 2500)), "no bar after a failed login");
  await seen(page.getByText("Nothing here yet"), "still nothing in the vault");
  await fail.close();

  step("a login made in the app; a new password typed on the page is a question");
  const old = "Old-Pass-1x";
  await page.getByRole("button", { name: "Add login" }).click();
  await page.getByLabel("Title").fill("Change");
  await page.getByLabel("Username").fill("jubarte");
  await page.getByLabel("Password", { exact: true }).fill(old);
  await page.getByLabel("Website 1").fill("change.example");
  await page.getByRole("button", { name: "Add login" }).click();
  await seen(toast(page, "Saved Change"), "the login added");
  const typed = "Typed-Change-9";
  const plain = await chrome.open("https://change.example/plain.html");
  await waitValue(plain, "#pass", old);
  await plain.fill("#pass", typed);
  await submit(plain, "welcome.html");
  const ask = await barOn(plain);
  expect(/^Update password\?/.test(ask.text), `asks first: ${ask.text}`);
  await clickBar(plain, "Update");
  await plain.close();

  step("a password Obskure generated for the site replaces it without asking, the old one in history");
  const change = await chrome.open("https://change.example/change.html");
  if ((await valueOf(change, "#cur")) !== typed) {
    await pick(change, "#cur", "jubarte");
    await waitValue(change, "#cur", typed);
  }
  await pick(change, "#n1", "Strong password");
  const fresh = await until(async () => (await valueOf(change, "#n1")) || null, 6000, "a generated password");
  expect((await valueOf(change, "#n2")) === fresh, "the confirmation too");
  await change.click("[type=submit]");
  const updated = await savedOn(change);
  expect(updated.text.startsWith("Saved jubarte"), `saved without asking: ${updated.text}`);
  await change.close();
  await find(page, "change.example");
  await until(async () => (await revealed(page)) === fresh, 6000, "the generated password in the app");
  const past = await history(page);
  expect(past[0] === typed && past[1] === old, `history keeps the old ones: ${past.join(", ")}`);

  step("with automatic saving off, a new login is a question");
  await openSettings(page, "Browser");
  await page.getByRole("switch", { name: "Save logins automatically" }).click();
  await until(async () => !(await switchState(page, "Save logins automatically")), 4000, "the switch off");
  await page.getByRole("button", { name: "Vault" }).click();
  const asked = await chrome.open("https://ask.example/plain.html");
  await asked.fill("#user", "ada@ask.example");
  await asked.fill("#pass", "Asked-Pass-3");
  await submit(asked, "welcome.html");
  const question = await barOn(asked);
  expect(/^Save login\?/.test(question.text), `asks first: ${question.text}`);
  await clickBar(asked, "Save");
  await asked.close();
  await find(page, "ask.example");
  expect((await revealed(page)) === "Asked-Pass-3", "saved on the answer");

  step("one-time code");
  const otpSecret = "JBSWY3DPEHPK3PXPJBSWY3DP";
  await find(page, "change.example");
  await page.getByRole("button", { name: "Edit" }).click();
  await page.getByLabel("Authenticator key").fill(otpSecret);
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await seen(page.getByRole("button", { name: /^Code \d{6}/ }), "the item shows its code");
  const otpPage = await chrome.open("https://change.example/otp.html");
  const otpMenu = await openMenuAt(otpPage, "#code");
  expect(otpMenu.rows.length === 1, `one login with a code, got ${otpMenu.rows.length}`);
  await humanClick(otpPage, otpMenu.rows[0].box);
  const code = await until(async () => (await valueOf(otpPage, "#code")) || null, 6000, "the code");
  expect(codesNow(otpSecret).includes(code), `the page got a current code, ${code}`);
  await otpPage.close();

  step("close Chromium; kill the app and start it again; reopen Chromium: filled on load");
  await s.chrome.close();
  s.chrome = undefined;
  kill(s.app.child.pid);
  await s.app.stop();
  s.app = await startApp(s.profile, { exe: s.inst.exe, port: s.port });
  page = s.app.page;
  expect(windowState(s.app.child.pid) === "visible", "a normal start shows the window");
  await unlock(page, vault);
  s.chrome = await openChromium({ profile: join(s.profile.root, "chrome"), extension: s.inst.extension, env: s.env });
  const again = await s.chrome.open("https://change.example/plain.html");
  await waitValue(again, "#pass", fresh, 10_000);
  await sleep(200);
  await again.close();
}
