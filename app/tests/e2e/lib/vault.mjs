// The steps a person takes to make and open a vault, shared by the scenarios.
import { nextCode } from "./totp.mjs";

export class Failure extends Error {}

export function expect(ok, message) {
  if (!ok) throw new Failure(message);
}

export async function seen(locator, message, timeout = 10_000) {
  try {
    await locator.first().waitFor({ state: "visible", timeout });
  } catch {
    throw new Failure(message);
  }
}

export async function gone(locator, message, timeout = 10_000) {
  try {
    await locator.first().waitFor({ state: "detached", timeout });
  } catch {
    throw new Failure(message);
  }
}

/// Reads the authenticator key off the enrollment step.
export async function readSecret(page) {
  await page.getByRole("button", { name: /Show key/ }).click();
  const key = page.getByLabel("Authenticator key");
  await seen(key, "authenticator key");
  return (await key.textContent()).replace(/\s/g, "");
}

/// Onboarding from the welcome screen to the end of the recovery key check.
/// Returns what a person would have written down.
export async function createVault(page, password) {
  await page.getByRole("button", { name: "Create vault" }).click();
  await seen(page.getByRole("heading", { name: "Master password" }), "password step");
  await page.getByLabel("Master password", { exact: true }).fill(password);
  await page.getByLabel("Repeat it").fill(password);
  const cont = page.getByRole("button", { name: "Continue" });
  await page.waitForFunction((el) => !el.disabled, await cont.elementHandle(), { timeout: 10_000 });
  await cont.click();

  await seen(page.getByRole("heading", { name: "Authenticator" }), "authenticator step", 30_000);
  const secret = await readSecret(page);
  await page.getByLabel("Code from the app").fill(await nextCode(secret));

  await seen(page.getByRole("heading", { name: "Recovery key" }), "recovery key step");
  const groups = await page.locator(".rk-chars").allTextContents();
  expect(groups.length === 8 && groups.every((g) => /^[0-9A-Z]{4}$/.test(g)), `eight groups, got ${groups.join(" ")}`);
  await page.getByRole("button", { name: "Print" }).click();
  await page.getByRole("button", { name: "I saved it" }).click();
  await seen(page.getByRole("heading", { name: "Check the key" }), "check step");
  const labels = await page.locator(".answer .ob-field-label").allTextContents();
  const fields = page.locator(".answer input");
  for (const [i, label] of labels.entries()) {
    await fields.nth(i).fill(groups[Number(label.replace(/\D/g, "")) - 1]);
  }
  await page.getByRole("button", { name: "Create vault" }).click();
  await seen(page.getByRole("heading", { name: "Browser" }), "browser step", 30_000);
  return { password, secret, groups };
}

/// Locks from the rail. The app then replaces its WebView: returns the new page.
export async function lock(app) {
  // The page may go away before the click returns.
  await app.page.getByRole("button", { name: /^Lock now\./ }).click().catch(() => {});
  const page = await app.relink();
  await seen(page.getByLabel("Master password"), "the lock screen");
  return page;
}

/// Password, then a fresh authenticator code, then the vault list.
export async function unlock(page, vault) {
  const pw = page.getByLabel("Master password");
  await seen(pw, "the lock screen", 20_000);
  await pw.fill(vault.password);
  await pw.press("Enter");
  const code = page.getByLabel("Authenticator code");
  await seen(code, "the code step", 30_000);
  await code.fill(await nextCode(vault.secret));
  await seen(page.getByRole("listbox"), "the vault list after unlocking");
}

export const toast = (page, text) => page.locator(".ob-toast", { hasText: text });
