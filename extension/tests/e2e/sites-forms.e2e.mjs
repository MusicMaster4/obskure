// GitHub, Instagram and WordPress login forms, GitHub's code and password
// change pages, and an Instagram style signup. Pages in tests/pages/sites.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { barOn, ITEMS, launch, moonOf, moonsOn, openMenuAt, pick, shown, sleep, until, valueOf, waitValue } from "./support.mjs";

const { github } = ITEMS;
const SITE = "https://login.example/sites";
let b;

before(async () => {
  b = await launch();
});
after(() => b?.close());

async function open(path) {
  const page = await b.context.newPage();
  await page.goto(`${SITE}/${path}`);
  return page;
}

test("GitHub: sign in, the code page, and changing the password", async () => {
  const page = await open("github.html");
  await moonOf(page, "#password");
  assert.deepEqual(await moonsOn(page, ["#query-builder-test"]), [], "the header search has no moon");
  await pick(page, "#login_field", "jubarte");
  await waitValue(page, "#password", github.password);
  await page.goto(`${SITE}/github-2fa.html`);
  await pick(page, "#app_totp", "GitHub");
  await waitValue(page, "#app_totp", github.otp);
  await page.goto(`${SITE}/github-settings.html`);
  await pick(page, "#user_old_password", "jubarte");
  await waitValue(page, "#user_old_password", github.password);
  await pick(page, "#user_new_password", "Strong password");
  const fresh = await until(async () => (await valueOf(page, "#user_new_password")) || null, 6000, "new password");
  assert.equal(await valueOf(page, "#user_confirm_new_password"), fresh);
  await page.close();
});

test("Instagram: the fill enables Log in, and a new password typed there is offered after the form goes away", async () => {
  const page = await open("instagram.html");
  await pick(page, "#ig-user", "jubarte");
  await waitValue(page, "#ig-pass", github.password);
  assert.equal(await page.locator("#ig-login").isDisabled(), false, "the page saw the input events");

  await page.reload();
  await page.fill("#ig-user", "insta_new");
  await page.fill("#ig-pass", "Typed-Insta-5");
  await page.click("#ig-login");
  const bar = await barOn(page);
  assert.match(bar.text, /Save login\?.*insta_new/);
  await page.close();
});

test("Instagram signup: only the password gets a moon, with a strong password and no saved logins", async () => {
  const page = await open("instagram-signup.html");
  const { rows } = await openMenuAt(page, "#su-pass");
  assert.deepEqual(rows.map((r) => r.text.split(" ").slice(0, 2).join(" ")), ["Strong password"]);
  assert.deepEqual(await moonsOn(page, ["#su-email", "#su-name", "#su-user"]), []);
  await page.close();
});

test("WordPress: the login fills, the moon steps left of the eye button", async () => {
  const page = await open("wp-login.html");
  const moon = await moonOf(page, "#user_pass");
  const eye = await page.locator(".wp-hide-pw").boundingBox();
  assert.ok(moon.box.x + moon.box.width <= eye.x, "the moon does not sit on the eye");
  await pick(page, "#user_login", "jubarte");
  await waitValue(page, "#user_pass", github.password);
  await page.close();
});

test("nothing where it does not belong: search, comments, cards, a bank keypad, an admin user editor", async () => {
  const quiet = {
    "wp-post.html": ["input[name=s]", "#author", "#email"],
    "checkout.html": ["#cc-name", "#cardnumber", "#exp", "#csc", "#zip"],
    "card-plain.html": ["#num", "#sec"],
    "bank-senha.html": ["#senha"],
    "wp-user-edit.html": ["#first_name", "#email", "#pass1"],
    "amazon-home.html": ["input[name=field-keywords]"],
  };
  const pages = await Promise.all(Object.keys(quiet).map((p) => open(p)));
  await sleep(1300);
  for (const [i, [path, selectors]] of Object.entries(quiet).entries()) {
    for (const sel of selectors) {
      await pages[i].locator(sel).scrollIntoViewIfNeeded();
      await sleep(150);
      assert.deepEqual(await moonsOn(pages[i], [sel]), [], `${path}: ${sel}`);
    }
  }
  await Promise.all(pages.map((p) => p.close()));
});

test("no save offer for a password typed on a bank keypad, or set for another user by an admin", async () => {
  const bank = await open("bank-senha.html");
  for (const key of ["1 ou 7", "2 ou 9", "3 ou 0", "4 ou 8"]) await bank.getByRole("button", { name: key }).click();
  await Promise.all([bank.waitForURL("**/bank-home.html"), bank.click("#entrar")]);

  const admin = await open("wp-user-edit.html");
  await admin.fill("#pass1", "Marta-New-Pass-3");
  await Promise.all([admin.waitForURL("**/wp-user-edit.html"), admin.click("#submit")]);

  await sleep(1500);
  assert.equal((await shown(bank, "bar")).length, 0, "bank");
  assert.equal((await shown(admin, "bar")).length, 0, "admin");
  const asked = b.requests("check").filter((r) => /bank-senha|wp-user-edit/.test(r.url));
  assert.equal(asked.length, 0, "the app was not even asked");
  await bank.close();
  await admin.close();
});
