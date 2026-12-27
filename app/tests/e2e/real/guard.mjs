// Part C of real.mjs: the app's own limits, and its life through the host. A browser that
// collects logins locks the app, which says why; unlocking in the rebuilt window carries
// on. Quitting from the tray keeps the extension away until a click, which starts the app
// through the host. An app that dies is started again by the host, and a new extension
// on disk is picked up once.
import { humanClick, openMenuAt, sleep, until, valueOf, waitValue } from "../../../../extension/tests/e2e/support.mjs";
import { appPids, connectApp, kill, quitApp, windowState } from "../lib/app.mjs";
import { expect, seen, unlock } from "../lib/vault.mjs";
import { popupSays } from "./stack.mjs";

export const SITES = Array.from({ length: 11 }, (_, i) => `a${String(i + 1).padStart(2, "0")}.example`);
export const CSV = `name,url,username,password,note\n${SITES.map((h, i) => `${h},https://${h}/,user${i + 1},Pass-${h}-42,`).join("\n")}\n`;
const GUARD_NOTE = "Locked: a browser asked for many logins at once.";

export async function guard(s, step) {
  const { chrome, vault, profile } = s;
  let page = s.app.page;

  step("ten different logins filled on page load in a row are fine; the eleventh locks the app");
  const tab = await chrome.context.newPage();
  for (const [i, host] of SITES.slice(0, 10).entries()) {
    await tab.goto(`https://${host}/plain.html`);
    await waitValue(tab, "#pass", `Pass-${host}-42`, 8000);
    expect((await valueOf(tab, "#user")) === `user${i + 1}`, `${host} gets its own login`);
  }
  await tab.goto(`https://${SITES[10]}/plain.html`);
  page = await s.app.relink();
  await seen(page.getByText(GUARD_NOTE), "the lock screen says why");
  expect((await valueOf(tab, "#pass")) === "", "the eleventh login never reached the page");
  await popupSays(s.popup, "Unlock Obskure to fill logins.");

  step("unlock in the rebuilt window: the eleventh fills now");
  await unlock(page, vault);
  await seen(s.popup.getByPlaceholder("Search"), "the popup is back to the vault");
  await waitValue(tab, "#pass", `Pass-${SITES[10]}-42`, 8000).catch(async () => {
    const menu = await openMenuAt(tab, "#user");
    await humanClick(tab, menu.rows[0].box);
    await waitValue(tab, "#pass", `Pass-${SITES[10]}-42`);
  });
  expect(!(await page.getByText(GUARD_NOTE).count()), "the note is gone once unlocked");

  step("quit, as the tray does (a debug app off screen has no tray): pages do not start the app again");
  const pid = s.app.child.pid;
  expect(quitApp(profile, s.inst.exe) === 0, "the second copy hands the quit over");
  await Promise.race([s.app.exited, sleep(10_000)]);
  expect(s.app.child.exitCode !== null, "the app quit");
  await s.app.stop();
  s.app = undefined;
  await popupSays(s.popup, "Start Obskure on this computer.");
  const login = await chrome.open(`https://${SITES[0]}/plain.html`);
  await chrome.open(`https://${SITES[1]}/plain.html`);
  await sleep(3000);
  expect(appPids(profile).length === 0, "no page started the app");

  step("a click on a moon starts it, through the host, in the background; the menu says locked");
  const menu = await openMenuAt(login, "#user");
  expect(menu.rows.length === 0 && /Locked/.test(menu.notes[0]?.text ?? ""), `the menu once it started: ${JSON.stringify(menu.notes)}`);
  const started = await until(() => {
    const found = appPids(profile);
    return found.length === 1 && found[0] !== pid ? found : null;
  }, 15_000, "the app started by the host");
  expect(windowState(started[0]) === "hidden", "the host starts the app in the background");
  s.attached = await connectApp(s.port);
  await unlock(s.attached.page, vault);
  await login.reload();
  await waitValue(login, "#pass", `Pass-${SITES[0]}-42`, 10_000);

  step("the app dies, the host starts it again, a new extension on disk reloads once");
  s.inst.bumpExtension("0.1.1");
  const workersBefore = chrome.started.length;
  let popup = await chrome.popup();
  await seen(popup.getByPlaceholder("Search"), "the popup in its vault view");
  kill(started[0]);
  await s.attached.close();
  s.attached = undefined;
  await until(() => chrome.started.length > workersBefore, 15_000, "the extension to reload");
  const version = await chrome.worker().evaluate(() => chrome.runtime.getManifest().version_name);
  expect(version === "0.1.1", `the extension runs the files on disk, got ${version}`);
  const again = await until(() => {
    const found = appPids(profile);
    return found.length === 1 && found[0] !== started[0] ? found : null;
  }, 15_000, "the app started again by the host");
  expect(windowState(again[0]) === "hidden", "in the background");
  s.attached = await connectApp(s.port);
  popup = await chrome.popup();
  await popupSays(popup, "Unlock Obskure to fill logins.");
  await popup.getByRole("button", { name: "Unlock", exact: true }).click();
  await until(() => windowState(again[0]) === "visible", 5000, "Unlock in the extension to show the app");
  await unlock(s.attached.page, vault);
  await seen(popup.getByPlaceholder("Search"), "the reloaded extension reconnects");
  const last = await chrome.open(`https://${SITES[2]}/plain.html`);
  await waitValue(last, "#pass", `Pass-${SITES[2]}-42`, 10_000);
  expect(chrome.started.length === workersBefore + 1, `one reload, saw ${chrome.started.length - workersBefore}`);
  const stored = await chrome.worker().evaluate(() => chrome.storage.local.get("reloadedFor"));
  expect(stored.reloadedFor === "0.1.1", `remembers the reload, ${JSON.stringify(stored)}`);
}
