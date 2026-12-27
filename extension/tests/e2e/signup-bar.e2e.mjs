// The default email bar on signup forms shaped like real ones: when it shows,
// what one click fills, how it gets out of the way, and where it never shows.
// Each test uses its own site, since the bar shows at most three times per site.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { barAfter, barGone, button, humanClick, launch, rowsOn, shown, signupBarOn, sleep, until, valueOf, waitValue } from "./support.mjs";

const EMAIL = "me@moon.example";
let b;

before(async () => {
  b = await launch({
    config: { defaultEmail: EMAIL, emails: ["work@moon.example", "old@moon.example"] },
    extraPages: {
      "/frame-signup.html": '<!doctype html><title>Outer</title><iframe src="https://inner-join.test/sites/github-signup.html" style="width:520px;height:720px;border:0"></iframe>',
      "/odd-login.html":
        '<!doctype html><title>Sign in</title><link rel="stylesheet" href="/style.css"><form action="/welcome.html"><h1>Welcome back</h1>' +
        '<label for="e">Email</label><input id="e" type="email" name="email"><label for="p">Password</label>' +
        '<input id="p" type="password" name="password" autocomplete="new-password"><a href="/forgot">Forgot password?</a>' +
        '<button type="submit">Sign in</button></form>',
    },
  });
});
after(() => b?.close());

async function open(url) {
  const page = await b.context.newPage();
  await page.goto(url);
  return page;
}

async function useBar(page) {
  await signupBarOn(page);
  await humanClick(page, (await button(page, "Use default email")).box);
}

const passwordIn = (page, sel) => until(async () => (await valueOf(page, sel)) || null, 6000, `password in ${sel}`);

const generated = (host) => b.requests("generate").filter((r) => r.url && new URL(r.url).host === host);

test("GitHub: one click fills the default email and a strong password, the username is left to the person", async () => {
  const page = await open("https://github-join.test/sites/github-signup.html");
  const bar = await signupBarOn(page);
  assert.match(bar.text, /me@moon\.example/);
  await useBar(page);
  await waitValue(page, "#email", EMAIL);
  const password = await passwordIn(page, "#password");
  assert.match(password, /^Gen-x{16}$/, "20 characters: the 15 the hint mentions is less than the default");
  assert.equal(await valueOf(page, "#login"), "");
  await barGone(page);
  const [req] = generated("github-join.test");
  assert.equal(req.url, "https://github-join.test/sites/github-signup.html", "kept in the recent passwords for the site");
  assert.equal(req.length, 20);
  await page.close();
});

test("Amazon: 'Mobile number or email', and the password goes into its confirmation too", async () => {
  const page = await open("https://amazon-join.test/sites/amazon-register.html");
  await useBar(page);
  await waitValue(page, "#ap_email", EMAIL);
  const password = await passwordIn(page, "#ap_password");
  assert.match(password, /^Gen-/);
  assert.equal(await valueOf(page, "#ap_password_check"), password);
  assert.equal(await valueOf(page, "#ap_customer_name"), "");
  await page.close();
});

test("a forum: username, email confirmation, rules on the page, terms to accept", async () => {
  const page = await open("https://forum-join.test/sites/forum-register.html");
  await useBar(page);
  await waitValue(page, "#r-email", EMAIL);
  assert.equal(await valueOf(page, "#r-email2"), EMAIL, "the confirmation gets the same address");
  const password = await passwordIn(page, "#r-pass");
  assert.match(password, /^Gen0x{12}$/, "16 at most and no symbols, as the page says");
  assert.equal(await valueOf(page, "#r-pass2"), password);
  assert.equal(await valueOf(page, "#r-user"), "");
  assert.equal(await page.isChecked("#r-terms"), false, "the terms stay the person's to accept");
  await page.close();
});

test("Facebook: nothing beside the login form, then the bar for the signup dialog and the late 'Re-enter email'", async () => {
  const page = await open("https://facebook-join.test/sites/facebook-signup.html");
  assert.equal(await barAfter(page), false, "a login form in sight: someone may mean to sign in");
  await page.click("#open-reg");
  await useBar(page);
  await waitValue(page, "#reg_email", EMAIL);
  await waitValue(page, "#reg_email_confirm", EMAIL);
  assert.match(await passwordIn(page, "#reg_pass"), /^Gen-/);
  assert.equal(await valueOf(page, "#first"), "");
  await page.close();
});

test("X: a signup layer opened by script, in two steps in the same page", async () => {
  const page = await open("https://x-join.test/sites/x-signup.html");
  assert.equal(await barAfter(page, 1000), false);
  await page.click("#create");
  await useBar(page);
  await waitValue(page, "#mail", EMAIL);
  assert.equal(await valueOf(page, "#name"), "");
  await page.click("#next");
  // The password step: offered with the address from the step before, never filled by itself.
  const rows = await rowsOn(page);
  assert.match(rows[0].text, /Strong password me@moon\.example/);
  assert.equal(await valueOf(page, "#pw"), "");
  await humanClick(page, rows[0].box);
  await until(async () => /^Gen-/.test(await valueOf(page, "#pw")), 6000, "password");
  await page.close();
});

test("Spotify: the address on the first page, then a strong password offered on the next", async () => {
  const page = await open("https://spotify-join.test/sites/spotify-signup.html");
  await useBar(page);
  await waitValue(page, "#username", EMAIL);
  await Promise.all([page.waitForURL("**/spotify-password.html**"), page.click("button[type=submit]")]);
  const rows = await rowsOn(page);
  assert.match(rows[0].text, /Strong password me@moon\.example/);
  await humanClick(page, rows[0].box);
  const password = await until(async () => (await valueOf(page, "#new-password")) || null, 6000, "password");
  assert.match(password, /^Gen-/);
  await page.close();
});

test("Reddit: a passwordless signup swapped in for the login gets the address only, once per page", async () => {
  const page = await open("https://reddit-join.test/sites/reddit-auth.html");
  assert.equal(await barAfter(page, 1000), false);
  await page.click("#to-signup");
  await useBar(page);
  await waitValue(page, "#se", EMAIL);
  await page.click("#to-login");
  await page.click("#to-signup");
  assert.equal(await barAfter(page), false, "the same page does not ask twice");
  assert.equal(generated("reddit-join.test").length, 0, "no password field, no password");
  await page.close();
});

test("the bar goes away as soon as the person types, focuses a password, or presses Esc", async () => {
  const page = await open("https://typing-join.test/sites/github-signup.html");
  await signupBarOn(page);
  await page.type("#login", "m");
  await barGone(page);
  assert.equal(await valueOf(page, "#email"), "");

  await page.goto("https://typing-join.test/sites/github-signup.html?2");
  await signupBarOn(page);
  await page.click("#password");
  await barGone(page);

  await page.goto("https://typing-join.test/sites/github-signup.html?3");
  await signupBarOn(page);
  await page.keyboard.press("Escape");
  await barGone(page);
  await page.close();
});

test("closing the bar keeps it away from that site; other sites still get it", async () => {
  const page = await open("https://closed-join.test/sites/github-signup.html");
  await signupBarOn(page);
  const close = await until(async () => (await shown(page, "icon"))[0], 4000, "close button");
  await humanClick(page, close.box);
  await barGone(page);
  await page.goto("https://www.closed-join.test/sites/amazon-register.html");
  assert.equal(await barAfter(page), false);
  await page.goto("https://open-join.test/sites/amazon-register.html");
  await signupBarOn(page);
  await page.close();
});

test("a site gets the bar three times in ten minutes, however often it reloads", async () => {
  const page = await open("https://reload-join.test/sites/amazon-register.html");
  await signupBarOn(page);
  for (let i = 0; i < 2; i += 1) {
    await page.reload();
    await signupBarOn(page);
  }
  await page.reload();
  assert.equal(await barAfter(page, 2000), false);
  await page.close();
});

test("never where it does not belong", async () => {
  const cases = [
    ["https://both-join.test/sites/shop-account.html", "a login form beside the signup"],
    ["https://blog-join.test/sites/blog.html", "newsletter boxes"],
    ["https://shop-join.test/sites/guest-checkout.html", "a guest checkout with an optional account"],
    ["https://odd-join.test/odd-login.html", "a login form that marks its password new-password"],
    ["https://login-join.test/plain.html", "a login form"],
    ["https://outer-join.test/frame-signup.html", "a signup form in a frame"],
    ["http://plain-join.example/sites/github-signup.html", "a page without https"],
  ];
  const pages = await Promise.all(cases.map(([url]) => open(url)));
  await sleep(2000);
  for (const [i, page] of pages.entries()) {
    assert.equal(await barAfter(page, 0), false, cases[i][1]);
    await page.close();
  }
});

test("no bar without a default email, or with an app from before it", async () => {
  b.setConfig({ defaultEmail: "" });
  try {
    const page = await open("https://unset-join.test/sites/github-signup.html");
    assert.equal(await barAfter(page, 2000), false);
    await page.close();
  } finally {
    b.setConfig({ defaultEmail: EMAIL });
  }
  b.setConfig({ legacy: true });
  try {
    const page = await open("https://legacy-join.test/sites/github-signup.html");
    assert.equal(await barAfter(page, 2000), false);
    await page.close();
  } finally {
    b.setConfig({ legacy: false });
  }
});
