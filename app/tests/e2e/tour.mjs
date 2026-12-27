// A first user's tour of the real debug app, with screenshots of every screen at
// 1080 x 720 and 820 x 560, and how long unlocking takes and how smooth the page stays.
//   node app/tests/e2e/tour.mjs [out folder]
// Images go to the folder given, or to obskure-tour in the temp folder. The window stays
// off screen; only file dialogs are answered from files.
import { mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { connectBridge } from "./lib/bridge.mjs";
import { makeProfile, startApp } from "./lib/app.mjs";
import { buildApp, buildUi } from "./lib/build.mjs";
import { nextCode, wrongCode } from "./lib/totp.mjs";
import { expect, readSecret, seen } from "./lib/vault.mjs";

const out = process.argv[2] ?? join(tmpdir(), "obskure-tour");
const SIZES = [
  { tag: "1080", width: 1080, height: 720 },
  { tag: "820", width: 820, height: 560 },
];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const CSV = `name,url,username,password,note
GitHub,https://github.com/login,ada-lovelace,Vq8#Lm2!pZr4-Kw9sT,
Google,https://accounts.google.com/,ada.lovelace@gmail.com,correct-Horse-battery-77,Recovery phone ends in 42
Netflix,https://www.netflix.com/login,ada.lovelace@gmail.com,netflix123,
Amazon,https://www.amazon.com/ap/signin,ada.lovelace@gmail.com,Tq3$Wn8@Hy5^Rb1,
Spotify,https://accounts.spotify.com/,ada-music,netflix123,
Dropbox,https://www.dropbox.com/login,ada.lovelace@gmail.com,Lk9!Fs2#Qp7&Zm4x,
Figma,https://www.figma.com/login,ada@studio.example,Fg6*Kd1!Ws8@Np3,
Notion,https://www.notion.so/login,ada@studio.example,Nt4#Xr7!Bm2$Hq9,
Discord,https://discord.com/login,ada#4821,Dc5!Lw8@Rt3^Ky6,
Steam,https://store.steampowered.com/login,ada_plays,summer2019,
Nubank,https://app.nubank.com.br/,123.456.789-00,Nb8#Qz2!Wm5&Lp1,
Old forum,http://forum.example.org/login,ada,forum,
`;

async function main() {
  buildUi();
  buildApp(["--example", "bridge-client"]);
  for (const s of SIZES) mkdirSync(join(out, s.tag), { recursive: true });
  const profile = makeProfile();
  let app;
  let bridge;
  const notes = [];
  try {
    app = await startApp(profile);
    const page = app.page;
    const cdp = await page.context().newCDPSession(page);
    const errors = [];
    page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
    page.on("pageerror", (e) => errors.push(String(e)));

    /// Both sizes of what is on screen now. `settle` waits for motion to finish first.
    const shot = async (name, settle = 700) => {
      await sleep(settle);
      for (const s of SIZES) {
        await cdp.send("Emulation.setDeviceMetricsOverride", { width: s.width, height: s.height, deviceScaleFactor: 1, mobile: false });
        await sleep(s.tag === "1080" ? 60 : 250);
        await page.screenshot({ path: join(out, s.tag, `${name}.png`) });
      }
      await cdp.send("Emulation.setDeviceMetricsOverride", { width: 1080, height: 720, deviceScaleFactor: 1, mobile: false });
    };

    await shot("01-welcome", 1200);
    await page.getByRole("button", { name: "Create vault" }).click();
    await seen(page.getByRole("heading", { name: "Master password" }), "password step");
    await page.getByLabel("Master password", { exact: true }).fill("orbit velvet");
    await shot("02-password-weak");
    const password = "tundra ember pilot lucid violet";
    await page.getByLabel("Master password", { exact: true }).fill(password);
    await page.getByLabel("Repeat it").fill(password);
    await shot("03-password-strong");
    const cont = page.getByRole("button", { name: "Continue" });
    let t = Date.now();
    await cont.click();
    await seen(page.getByRole("heading", { name: "Authenticator" }), "authenticator step", 30_000);
    notes.push(`setup_begin (Argon2id, device key): ${Date.now() - t} ms`);
    await shot("04-authenticator");
    const secret = await readSecret(page);
    await shot("05-authenticator-key");
    await page.getByLabel("Code from the app").fill(await nextCode(secret));
    await seen(page.getByRole("heading", { name: "Recovery key" }), "recovery key step");
    await shot("06-recovery");
    const groups = await page.locator(".rk-chars").allTextContents();
    await page.getByRole("button", { name: "I saved it" }).click();
    await seen(page.getByRole("heading", { name: "Check the key" }), "check step");
    await shot("07-recovery-check");
    const labels = await page.locator(".answer .ob-field-label").allTextContents();
    for (const [i, label] of labels.entries()) await page.locator(".answer input").nth(i).fill(groups[Number(label.replace(/\D/g, "")) - 1]);
    t = Date.now();
    await page.getByRole("button", { name: "Create vault" }).click();
    await seen(page.getByRole("heading", { name: "Browser" }), "browser step", 30_000);
    notes.push(`setup_finish: ${Date.now() - t} ms`);
    await shot("08-browser-waiting");

    bridge = connectBridge(profile.pipe);
    await bridge.event("unpaired");
    bridge.send({ cmd: "pair" });
    await bridge.event("code");
    await seen(page.locator(".pairing-code"), "pairing code in onboarding");
    await shot("09-browser-code");
    await page.getByRole("button", { name: "Allow" }).click();
    await bridge.event("paired");
    bridge.send({ cmd: "hello" });
    await bridge.event("session");
    await seen(page.getByText(/Connected to/), "connected");
    await shot("10-browser-connected");
    await page.getByRole("button", { name: /Next/ }).click();
    await seen(page.getByRole("heading", { name: "Import" }), "import step");
    await shot("11-import");
    const csv = join(profile.testDir, "passwords.csv");
    writeFileSync(csv, CSV);
    writeFileSync(join(profile.testDir, "dialog.txt"), csv);
    await page.getByRole("button", { name: "Choose CSV file" }).click();
    await seen(page.getByRole("button", { name: /^Import \d+ logins$/ }), "import preview");
    await shot("12-import-preview");
    await page.getByRole("button", { name: /^Import \d+ logins$/ }).click();
    await seen(page.getByText(/Added \d+ logins\./), "import result");
    await shot("13-import-done");
    await page.getByRole("button", { name: "Open the vault" }).click();
    await seen(page.getByRole("listbox"), "vault list");
    await shot("14-vault", 1000);

    await page.getByRole("option", { name: /GitHub/ }).click();
    await shot("15-detail");
    await page.getByRole("button", { name: "Edit" }).click();
    await page.getByLabel("Authenticator key").fill("JBSWY3DPEHPK3PXPJBSWY3DP");
    await page.getByLabel("Notes").fill("Recovery codes are in the safe.");
    await shot("16-editor");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await seen(page.getByRole("button", { name: /^Code \d{6}/ }), "code row");
    await shot("17-detail-otp");
    await page.getByRole("button", { name: "Show password" }).first().click();
    await shot("18-detail-revealed", 600);
    await page.getByRole("button", { name: "Hide password" }).first().click();
    await page.getByRole("option", { name: /Netflix/ }).click();
    await shot("19-detail-weak-reused");
    await page.getByRole("button", { name: "New item" }).click();
    await shot("20-new-item");
    await page.keyboard.press("Escape");
    const search = page.getByRole("searchbox", { name: "Search" });
    await search.fill("ada.lovelace");
    await shot("21-search");
    await search.fill("zzz");
    await shot("22-search-none");
    await search.fill("");

    await page.getByRole("button", { name: "Generator" }).click();
    await shot("23-generator");
    await page.getByRole("radio", { name: /Words/ }).click().catch(() => notes.push("no Words radio in the generator"));
    await shot("24-generator-words");
    await page.getByRole("button", { name: "Health" }).click();
    await shot("25-health", 1200);
    await page.getByRole("button", { name: "Settings" }).click();
    await shot("26-settings-security");
    await page.getByRole("button", { name: "Change", exact: true }).click();
    await shot("27-settings-change-password");
    await page.keyboard.press("Escape");
    for (const [n, section] of [["28", "Browser"], ["29", "Backup"], ["30", "Updates"]]) {
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: section }).click();
      await shot(`${n}-settings-${section.toLowerCase()}`);
    }
    await page.getByRole("button", { name: "Vault" }).click();
    await page.getByRole("option", { name: /Old forum/ }).click();
    await page.getByRole("button", { name: "Delete" }).click();
    await shot("31-after-delete");
    const deleted = page.getByRole("button", { name: /\d+ deleted/ });
    if (await deleted.count()) {
      await deleted.first().click();
      await shot("32-deleted");
      await page.getByRole("button", { name: "Vault" }).click();
    } else notes.push("no way to the deleted items from the vault");

    const second = connectBridge(profile.pipe);
    await second.event("unpaired");
    second.send({ cmd: "pair" });
    await seen(page.getByRole("dialog"), "pairing dialog");
    await shot("33-pairing-dialog");
    await page.getByRole("button", { name: "Deny" }).click();
    await second.close();

    await page.getByRole("button", { name: /^Lock\./ }).click();
    await seen(page.getByLabel("Master password"), "lock screen");
    await shot("34-locked", 1200);
    const pw = page.getByLabel("Master password");
    await pw.fill("not the password at all");
    await pw.press("Enter");
    await seen(page.getByText(/Wrong password\./), "wrong password");
    await shot("35-wrong-password");

    // Unlocking: how long, and whether the page keeps drawing frames meanwhile.
    await page.evaluate(() => {
      const w = window;
      w.__frames = [];
      w.__long = [];
      let last = performance.now();
      const tick = (now) => {
        w.__frames.push(now - last);
        last = now;
        if (w.__frames.length < 2000) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
      new PerformanceObserver((l) => l.getEntries().forEach((e) => w.__long.push(Math.round(e.duration)))).observe({ type: "longtask", buffered: false });
    });
    await pw.fill(password);
    t = Date.now();
    await pw.press("Enter");
    await seen(page.getByLabel("Authenticator code"), "code step", 30_000);
    const unlockMs = Date.now() - t;
    const frames = await page.evaluate(() => {
      const f = window.__frames.slice(1);
      return { count: f.length, max: Math.round(Math.max(...f)), over50: f.filter((x) => x > 50).length, long: window.__long };
    });
    notes.push(`unlock (password to code step): ${unlockMs} ms; frames ${frames.count}, longest gap ${frames.max} ms, gaps over 50 ms ${frames.over50}, long tasks ${JSON.stringify(frames.long)}`);
    await shot("36-code-step");
    await page.getByLabel("Authenticator code").fill(wrongCode(secret));
    await seen(page.getByText(/Wrong code\./), "wrong code");
    await shot("37-wrong-code");
    t = Date.now();
    await page.getByLabel("Authenticator code").fill(await nextCode(secret));
    await seen(page.getByRole("listbox"), "vault after the code");
    notes.push(`code to vault list: ${Date.now() - t} ms (includes the opening motion)`);
    await page.getByRole("button", { name: /^Lock\./ }).click();
    await seen(page.getByLabel("Master password"), "lock screen");
    await page.getByRole("button", { name: "Use recovery key" }).click();
    await shot("38-recovery");
    await page.getByRole("button", { name: /Back/ }).first().click().catch(() => notes.push("no Back on the recovery screen"));
    for (let i = 0; i < 6; i += 1) {
      const gate = page.getByLabel("Master password");
      if (!(await gate.isEnabled())) break;
      await gate.fill(`wrong ${i}`);
      await gate.press("Enter");
      await page.waitForFunction(() => !document.querySelector(".gate-go[aria-busy='true']"), null, { timeout: 15_000 }).catch(() => {});
      await sleep(400);
    }
    await shot("39-throttled", 300);
    expect(errors.length === 0, `page errors: ${errors.join(" | ")}`);
    console.log(notes.join("\n"));
    console.log(`screenshots in ${out}`);
  } catch (error) {
    console.log("FAILED:", error.message);
    console.log(notes.join("\n"));
    const text = await app?.page.evaluate(() => document.body.innerText).catch(() => null);
    if (text) console.log("page text:\n" + text);
    process.exitCode = 1;
  } finally {
    await bridge?.close().catch(() => {});
    await app?.stop();
    profile.dispose();
  }
}

await main();
