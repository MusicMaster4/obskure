// One person's computer for a part of real.mjs: a throwaway profile, the debug app started
// from a folder laid out like the install, Playwright's Chromium with the extension from
// that folder, and the two paired. Parts run side by side, each with its own stack.
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { humanClick, shown, sleep, until } from "../../../../extension/tests/e2e/support.mjs";
import { appEnv, appPids, freePort, kill, makeProfile, startApp } from "../lib/app.mjs";
import { developerMode, openChromium } from "../lib/chrome.mjs";
import { install } from "../lib/install.mjs";
import { createVault, expect, gone, seen } from "../lib/vault.mjs";

/// Prints each step of part `tag` with the time the one before took.
export function stepper(tag) {
  let name = null;
  let at = Date.now();
  return (next) => {
    const now = Date.now();
    if (name) console.log(`[${tag}] ${name}  ${((now - at) / 1000).toFixed(1)}s`);
    name = next;
    at = now;
  };
}

/// Fills `s` with a profile and an app through onboarding, the extension loaded from the
/// install folder and paired, then the import step: `csv` imported, or skipped. `inst` is
/// shared when the host must start this app. `closeStack(s)` cleans up after a failure too.
export async function openStack(s, { inst, csv, password, reloads = false }) {
  const profile = makeProfile();
  s.profile = profile;
  s.inst = inst ?? install(join(profile.root, "Obskure"));
  s.port = await freePort();
  s.env = appEnv(profile, s.port);
  s.app = await startApp(profile, { exe: s.inst.exe, port: s.port });
  const page = s.app.page;
  s.vault = await createVault(page, password);
  const path = await until(async () => (await page.locator(".bsetup-path .mono").textContent()).trim(), 5000, "the extension folder");
  expect(path === s.inst.extension, `the app shows its extension folder, got ${path}`);

  s.chrome = await openChromium({ profile: join(profile.root, "chrome"), extension: path, env: s.env });
  // Without Developer mode Chromium disables an unpacked extension that reloads itself.
  if (reloads) await developerMode(s.chrome.context);
  s.popup = await s.chrome.popup();
  await s.popup.getByRole("button", { name: "Connect", exact: true }).click();
  const extCode = (await s.popup.locator(".pp-code").getAttribute("aria-label")).replace(/\D/g, "");
  const appCode = (await page.locator(".pairing-code").getAttribute("aria-label")).replace(/\D/g, "");
  expect(extCode.length === 6 && extCode === appCode, `codes match: extension ${extCode}, app ${appCode}`);
  await page.getByRole("button", { name: "Allow" }).click();
  await seen(page.getByText(/Connected to/), "the app says connected");
  await seen(s.popup.getByPlaceholder("Search"), "the popup opens its vault view");
  await page.getByRole("button", { name: /Next/ }).click();
  if (csv) {
    const file = join(profile.testDir, "logins.csv");
    writeFileSync(file, csv);
    writeFileSync(join(profile.testDir, "dialog.txt"), file);
    await page.getByRole("button", { name: "Choose CSV file" }).click();
    await page.getByRole("button", { name: /^Import \d+ logins$/ }).click();
    await page.getByRole("button", { name: "Open the vault" }).click();
    await seen(page.getByRole("listbox"), "the vault list");
  } else {
    await page.getByRole("button", { name: "Skip" }).click();
    await seen(page.getByRole("button", { name: "Add login" }), "the empty vault");
  }
}

/// Chromium first, so its host cannot start the app again, then the app, then the folders.
/// Returns what was left behind.
export async function closeStack(s) {
  const left = [];
  if (!s.profile) return left;
  await Promise.race([s.chrome?.close().catch(() => {}), sleep(5000)]);
  await s.app?.stop();
  await s.attached?.close();
  // One the host started.
  for (const pid of appPids(s.profile)) kill(pid);
  const ended = await until(() => appPids(s.profile).length === 0, 5000, "the app to end").catch(() => false);
  if (!ended) for (const pid of appPids(s.profile)) left.push(`app ${pid}`);
  s.profile.dispose();
  if (existsSync(s.profile.root)) left.push(`folder ${s.profile.root}`);
  return left;
}

export async function submit(page, next) {
  await Promise.all([page.waitForURL(`**/${next}`), page.click("[type=submit]")]);
}

/// Clicks `label` in our bar and waits for the bar to close.
export async function clickBar(page, label) {
  const button = (await shown(page, "btn")).find((b) => b.text === label);
  expect(button, `the bar has ${label}`);
  await humanClick(page, button.box);
  await until(async () => (await shown(page, "bar")).length === 0, 4000, "the bar to close");
}

/// The app's list filtered by `query`; with `count` 1 the match is opened.
export async function find(page, query, count = 1) {
  const search = page.getByRole("searchbox", { name: "Search" });
  await search.fill(query);
  const option = page.getByRole("option");
  await until(async () => (await option.count()) === count, 6000, `${count} match for ${query}`);
  if (count === 1) await option.first().click();
}

/// Shows the open item's password, reads it and hides it again.
export async function revealed(page) {
  await page.getByRole("button", { name: "Show password" }).first().click();
  const value = page.locator('.ob-obscured[data-state="shown"] .ob-obscured-text').first();
  await seen(value, "a revealed password");
  const text = (await value.textContent()).trim();
  await page.getByRole("button", { name: "Hide password" }).first().click();
  await gone(value, "the password hidden again");
  return text;
}

/// The open item's password history, newest first.
export async function history(page) {
  await page.getByRole("button", { name: /^History \(\d+\)$/ }).click();
  const rows = page.getByRole("region", { name: "Password history" }).locator(".history-pw");
  await seen(rows, "the password history");
  const out = (await rows.allTextContents()).map((t) => t.trim());
  await page.getByRole("button", { name: "Hide history" }).click();
  return out;
}

export async function popupSays(popup, text) {
  await seen(popup.getByText(text), `the popup says "${text}"`);
}

/// The shortcut on `page`. Chromium leaves the suggested key unassigned for an extension
/// loaded from the command line, and Playwright's key presses never reach chrome.commands,
/// so the worker's own listener is called, with the tab Chrome would pass.
export async function shortcut(chrome, page) {
  await page.bringToFront();
  await chrome.worker().evaluate(async () => {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    chrome.commands.onCommand.dispatch("fill", tab);
  });
}

/// A switch in Settings, by its label.
export async function switchState(page, name) {
  return (await page.getByRole("switch", { name }).getAttribute("aria-checked")) === "true";
}

export async function openSettings(page, section) {
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("button", { name: section }).click();
}
