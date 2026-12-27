// Part A of real.mjs: the life of a password from signing up. A default email set in the
// app, one click on a signup page, "Saved", the login in the app and in Recent, filled on
// the next visit; another address typed by hand gets only the password; the shortcut on
// signup and login forms; a lock in the middle, and on in the rebuilt window.
import { barGone, button, humanClick, openMenuAt, pick, rowsOn, savedOn, signupBarOn, sleep, until, valueOf, waitValue } from "../../../../extension/tests/e2e/support.mjs";
import { expect, lock, seen, unlock } from "../lib/vault.mjs";
import { find, openSettings, popupSays, revealed, shortcut, submit, switchState } from "./stack.mjs";

const EMAIL = "ada@lovelace.example";
const OTHER = "ada@work.example";

export async function signup(s, step) {
  const { chrome, popup, vault } = s;
  let page = s.app.page;

  step("new vaults save and fill by themselves; set a default email");
  await openSettings(page, "Browser");
  expect(await switchState(page, "Save logins automatically"), "saving without asking is on for a new vault");
  expect(await switchState(page, "Fill when a page opens"), "filling on page load is on for a new vault");
  const field = page.getByLabel("Default email");
  await field.fill(EMAIL);
  await field.press("Enter");
  await seen(page.getByText("Saved.", { exact: true }), "the address saved");
  await page.getByRole("button", { name: "Vault" }).click();

  step("a signup page offers it; one click fills the address and a strong password; Saved");
  const join = await chrome.open("https://github.example/sites/github-signup.html");
  const bar = await signupBarOn(join);
  expect(bar.text.includes(EMAIL), `the bar shows the address: ${bar.text}`);
  await humanClick(join, (await button(join, "Use default email")).box);
  await waitValue(join, "#email", EMAIL);
  const password = await until(async () => (await valueOf(join, "#password")) || null, 6000, "a generated password");
  expect(password.length === 20, `20 characters, got ${password.length}`);
  await join.click("#login");
  await join.keyboard.type("ada-lovelace");
  await submit(join, "sites/github-welcome.html");
  const saved = await savedOn(join);
  expect(saved.text === `Saved ${EMAIL} Undo`, `saved without asking: ${saved.text}`);
  await join.close();

  step("the app has it: the site, the address, the password; Recent has it too");
  await find(page, "github.example");
  const detail = page.locator(".detail");
  await seen(detail.getByText(EMAIL, { exact: true }), "the default email as the username");
  await seen(detail.getByRole("button", { name: "github.example", exact: true }), "the site");
  expect((await revealed(page)) === password, "the app holds the password handed to the page");
  await page.getByRole("button", { name: "Generator" }).click();
  const recent = page.locator(".recent-row", { hasText: "github.example" });
  await seen(recent, "the password in Recent, with its site");
  await recent.getByRole("button", { name: "Show password for github.example" }).click();
  const kept = recent.locator('.ob-obscured[data-state="shown"] .ob-obscured-text');
  await seen(kept, "the recent password shown");
  expect((await kept.textContent()).trim() === password, "Recent keeps the same password");
  await page.getByRole("button", { name: "Vault" }).click();

  step("coming back fills by itself, never submits; a related host fills only on a click");
  const back = await chrome.open("https://github.example/sites/github.html");
  await waitValue(back, "#login_field", EMAIL);
  await waitValue(back, "#password", password);
  await sleep(300);
  expect(back.url().endsWith("/sites/github.html"), "filling never submits");
  const sso = await chrome.open("https://sso.github.example/plain.html");
  await sleep(800);
  expect((await valueOf(sso, "#pass")) === "", "a related host is not filled on load");
  await pick(sso, "#user", EMAIL);
  await waitValue(sso, "#pass", password);
  const evil = await chrome.open("https://github-example.test/plain.html");
  await sleep(800);
  const none = await openMenuAt(evil, "#user");
  expect(none.rows.length === 0 && /No logins here/.test(none.notes[0]?.text), `another site: ${JSON.stringify(none.notes)}`);
  expect((await valueOf(evil, "#pass")) === "", "nothing filled on another site");
  await evil.close();

  step("typing another address: the bar goes, the offer fills only the password; Saved");
  const shop = await chrome.open("https://amazon.example/sites/amazon-register.html");
  await signupBarOn(shop);
  await shop.fill("#ap_customer_name", "Ada Lovelace");
  await shop.click("#ap_email");
  await shop.keyboard.type(OTHER);
  await barGone(shop);
  const offer = await until(async () => (await rowsOn(shop)).find((r) => r.text.includes("Strong password")), 6000, "the offer");
  expect(offer.text.includes(OTHER), `the offer names the typed address: ${offer.text}`);
  await humanClick(shop, offer.box);
  const second = await until(async () => (await valueOf(shop, "#ap_password")) || null, 6000, "a password");
  expect((await valueOf(shop, "#ap_password_check")) === second, "the confirmation too");
  expect((await valueOf(shop, "#ap_email")) === OTHER, "the typed address stays");
  expect(second !== password, "a new password");
  await submit(shop, "sites/amazon-home.html");
  const saved2 = await savedOn(shop);
  expect(saved2.text.startsWith(`Saved ${OTHER}`), `saved with the typed address: ${saved2.text}`);
  await shop.close();

  step("the shortcut on a signup form: the default email and a strong password");
  const forum = await chrome.open("https://forum.example/sites/forum-register.html");
  await signupBarOn(forum);
  await shortcut(chrome, forum);
  await waitValue(forum, "#r-email", EMAIL);
  await waitValue(forum, "#r-email2", EMAIL);
  const third = await until(async () => (await valueOf(forum, "#r-pass")) || null, 6000, "a password");
  expect(third.length >= 10 && third.length <= 16 && /^[A-Za-z0-9]+$/.test(third), `within the form's rules: ${third}`);
  expect((await valueOf(forum, "#r-pass2")) === third, "the confirmation too");
  expect((await valueOf(forum, "#r-user")) === "", "the username is left to the person");
  await barGone(forum);
  await forum.close();

  step("the shortcut on a login form fills the one saved login");
  await back.fill("#login_field", "");
  await back.fill("#password", "");
  await sleep(300);
  expect((await valueOf(back, "#password")) === "", "nothing fills it by itself");
  await shortcut(chrome, back);
  await waitValue(back, "#login_field", EMAIL);
  await waitValue(back, "#password", password);
  await back.close();

  step("lock in the middle: the window is rebuilt, the extension follows");
  await sso.evaluate(() => (window.sameDocument = true));
  await sso.fill("#user", "");
  await sso.fill("#pass", "");
  page = await lock(s.app);
  await popupSays(popup, "Unlock Obskure to fill logins.");
  const locked = await openMenuAt(sso, "#user");
  expect(locked.rows.length === 0 && /Locked/.test(locked.notes[0]?.text), "the page menu says locked");

  step("unlock in the rebuilt window: the extension carries on without a reload");
  await unlock(page, vault);
  await seen(popup.getByPlaceholder("Search"), "the popup is back to the vault");
  await pick(sso, "#user", EMAIL);
  await waitValue(sso, "#pass", password);
  expect(await sso.evaluate(() => window.sameDocument === true), "the page was never reloaded");
  await find(page, "amazon.example");
  await seen(page.locator(".detail").getByText(OTHER, { exact: true }), "the typed address saved in the app");
  expect((await revealed(page)) === second, "with the offered password");
}
