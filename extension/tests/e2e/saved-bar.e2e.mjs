// "Saved" stays eight seconds, and waits while the pointer rests on it, so
// Undo is never pulled away from under someone about to click it.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { launch, savedOn, shown, sleep, until } from "./support.mjs";

let b;

before(async () => {
  b = await launch();
});
after(() => b?.close());

async function signIn(host, username) {
  const page = await b.context.newPage();
  await page.goto(`https://${host}/plain.html`);
  await page.fill("#user", username);
  await page.fill("#pass", "Timer-Pass-1");
  await Promise.all([page.waitForURL("**/welcome.html"), page.click("button[type=submit]")]);
  return page;
}

test("Saved goes away by itself after eight seconds, but not while the pointer rests on it", async () => {
  const [alone, held] = await Promise.all([signIn("timer-alone.test", "alone@x.example"), signIn("timer-held.test", "held@x.example")]);
  const [bar] = await Promise.all([savedOn(held), savedOn(alone)]);
  const since = Date.now();
  await sleep(6000);
  assert.equal((await shown(alone, "bar")).length, 1, "still there before eight seconds");
  // Two seconds left: the pointer comes to rest on it.
  await held.mouse.move(bar.box.x + 40, bar.box.y + bar.box.height / 2, { steps: 3 });
  await until(async () => (await shown(alone, "bar")).length === 0, 4000, "Saved to go");
  assert.ok(Date.now() - since > 7000);
  await sleep(1500);
  assert.equal((await shown(held, "bar")).length, 1, "kept while the pointer is on it");
  // Once the pointer leaves, a few seconds more, never less than the time to read it.
  const left = Date.now();
  await held.mouse.move(5, 700, { steps: 3 });
  await until(async () => (await shown(held, "bar")).length === 0, 5000, "Saved to go once the pointer leaves");
  assert.ok(Date.now() - left > 2000);
  await alone.close();
  await held.close();
});
