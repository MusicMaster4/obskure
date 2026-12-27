// Logins built the way Google, Microsoft and Amazon build them: one step at
// a time, in one page or across pages, then a code. Pages in tests/pages/sites.
// After a step changes, the old step's moon lingers until the next scan, a
// quarter of a second, so the tests wait that long before clicking a moon.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { humanClick, ITEMS, launch, moonsOn, openMenuAt, pick, savedOn, sleep, valueOf, waitValue } from "./support.mjs";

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

test("Google: email, password and code steps in one page", async () => {
  const page = await open("google.html");
  await pick(page, "#identifierId", "jubarte");
  await waitValue(page, "#identifierId", github.username);
  await page.click("#next1");
  await sleep(500);
  await pick(page, "#passwd", "jubarte");
  await waitValue(page, "#passwd", github.password);
  await page.click("#next2");
  await sleep(500);
  // The code field shares the form with the hidden email and password.
  const { rows } = await openMenuAt(page, "#totpPin");
  assert.equal(rows.length, 1, "only the login with a code is offered");
  await humanClick(page, rows[0].box);
  await waitValue(page, "#totpPin", github.otp);
  await Promise.all([page.waitForURL("**/google-home.html"), page.click("#next3")]);
  await sleep(1200);
  assert.deepEqual(await moonsOn(page, ["input[name=q]"]), [], "a search box is not a login");
  await page.close();
});

test("Google: a new login typed in two steps is saved with the email from the first", async () => {
  const page = await open("google.html");
  await page.fill("#identifierId", "new@mail.example");
  await page.click("#next1");
  await page.fill("#passwd", "Typed-Pass-91");
  await page.click("#next2");
  const bar = await savedOn(page);
  assert.match(bar.text, /Saved new@mail\.example/);
  await page.close();
});

test("Microsoft: email, then password in the same form, then a code page", async () => {
  const page = await open("microsoft.html");
  await pick(page, "#i0116", "jubarte");
  await waitValue(page, "#i0116", github.username);
  await page.click("#idSIButton9");
  await sleep(500);
  await pick(page, "#i0118", "jubarte");
  await waitValue(page, "#i0118", github.password);
  await page.goto(`${SITE}/microsoft-otc.html`);
  await pick(page, "#idTxtBx_SAOTCC_OTC", "GitHub");
  await waitValue(page, "#idTxtBx_SAOTCC_OTC", github.otp);
  await page.close();
});

test("Amazon: \"Sign in or create account\", then the password on the next page, then saved", async () => {
  const page = await open("amazon.html");
  await sleep(1200);
  assert.deepEqual(await moonsOn(page, ["#twotabsearchtextbox", "#ap_email"]), ["#ap_email"], "the email step has a moon, the search box none");
  await page.fill("#ap_email", "shopper@mail.example");
  await Promise.all([page.waitForURL("**/amazon-pass.html**"), page.click("#continue-input")]);
  await page.fill("#ap_password", "Typed-Amz-77");
  await Promise.all([page.waitForURL("**/amazon-home.html"), page.click("#signInSubmit")]);
  const bar = await savedOn(page);
  assert.match(bar.text, /Saved shopper@mail\.example/);
  const saves = b.requests("save").filter((r) => r.username === "shopper@mail.example");
  assert.deepEqual(saves.map((r) => [r.username, r.url, r.auto]), [["shopper@mail.example", `${SITE}/amazon-pass.html`, true]]);

  await page.goto(`${SITE}/amazon.html`);
  await pick(page, "#ap_email", "jubarte");
  await waitValue(page, "#ap_email", github.username);
  assert.equal(await valueOf(page, "#twotabsearchtextbox"), "");
  await page.close();
});
