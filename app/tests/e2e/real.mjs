// End to end with the real pieces: the debug obskure.exe and obskure-host.exe in folders
// laid out like the install, the built extension loaded from such a folder in Playwright's
// Chromium, the native host registered for Chromium only.
//   node app/tests/e2e/real.mjs [part...]     parts: signup, saving, guard (default all)
// The parts run side by side, each with its own vault, app, Chromium and pairing. They
// share the registered host; the one part that needs the host to start its app uses that
// host's folder as its install.
// OBSKURE_TEST_DIR sends the app's dialogs, clipboard, shell and printer to files, since
// this runs on a computer in use, and turns off the idle lock, which counts only Windows
// input and so would lock under synthetic input.
// Cleans up every folder, process, registry key and TPM key it makes.
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { tpmKeys } from "./lib/app.mjs";
import { buildApp, buildExtension, buildHost, buildUi } from "./lib/build.mjs";
import { install, registerHost, unregisterHost } from "./lib/install.mjs";
import { CSV, guard } from "./real/guard.mjs";
import { saving } from "./real/saving.mjs";
import { signup } from "./real/signup.mjs";
import { closeStack, openStack, stepper } from "./real/stack.mjs";

const PASSWORD = "tundra ember pilot lucid violet";

async function runPart(tag, name, run, options) {
  const step = stepper(tag);
  const s = {};
  const started = Date.now();
  try {
    step("onboarding and pairing");
    await openStack(s, { password: PASSWORD, ...options });
    await run(s, step);
    step(null);
    console.log(`[${tag}] ${name} passed in ${((Date.now() - started) / 1000).toFixed(1)}s`);
    return true;
  } catch (error) {
    console.log(`[${tag}] FAILED: ${error.message}`);
    const target = s.attached?.page ?? s.app?.page;
    const text = await target?.evaluate(() => document.body.innerText).catch(() => null);
    if (text) console.log(`[${tag}] app page text:\n${text}`);
    if (s.app) console.log(`[${tag}] app output:\n${s.app.log()}`);
    return false;
  } finally {
    for (const thing of await closeStack(s)) {
      console.log(`[${tag}] left behind: ${thing}`);
      process.exitCode = 1;
    }
  }
}

async function main() {
  const wanted = process.argv.slice(2);
  const keysBefore = tpmKeys();
  buildUi();
  buildExtension();
  buildApp();
  buildHost();
  const root = mkdtempSync(join(tmpdir(), "obskure-real-"));
  const host = install(join(root, "Obskure"));
  const started = Date.now();
  try {
    registerHost(host.manifest);
    const parts = [
      ["A", "signup", signup, {}],
      ["B", "saving", saving, {}],
      ["C", "guard", guard, { inst: host, csv: CSV, reloads: true }],
    ].filter(([, name]) => !wanted.length || wanted.includes(name));
    const results = await Promise.all(parts.map(([tag, name, run, options]) => runPart(tag, name, run, options)));
    if (results.every(Boolean)) console.log(`\nall passed in ${((Date.now() - started) / 1000).toFixed(1)}s`);
    else process.exitCode = 1;
  } finally {
    unregisterHost(host.manifest);
    rmSync(root, { recursive: true, force: true });
    const left = tpmKeys().filter((k) => !keysBefore.includes(k));
    if (left.length) {
      console.log("TPM keys left behind:", left);
      process.exitCode = 1;
    }
  }
}

await main();
