// Starts the debug app against throwaway folders and drives its WebView over CDP.
// The window opens off-screen and never takes focus.
import { chromium } from "playwright";
import { spawn, spawnSync, execFileSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../../../..", import.meta.url));
/// Where cargo builds, as cargo itself resolves it (environment or .cargo/config.toml).
export const TARGET =
  process.env.CARGO_TARGET_DIR ??
  JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: repo, encoding: "utf8" })).target_directory;
export const APP_EXE = join(TARGET, "debug", "obskure.exe");
export const BRIDGE_EXE = join(TARGET, "debug", "examples", "bridge-client.exe");
const TPM_PROVIDER = "Microsoft Platform Crypto Provider";

export function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/// One vault's worth of folders and names. `dispose()` removes them and the TPM key.
export function makeProfile() {
  const root = mkdtempSync(join(tmpdir(), "obskure-e2e-"));
  const dataDir = join(root, "data");
  const testDir = join(root, "desk");
  mkdirSync(dataDir);
  mkdirSync(testDir);
  writeFileSync(join(dataDir, "settings.json"), JSON.stringify({ autoUpdate: false, launchAtLogin: false }));
  const tag = createHash("sha256").update(dataDir).digest("hex").slice(0, 16);
  return {
    root,
    dataDir,
    testDir,
    tag,
    pipe: `\\\\.\\pipe\\obskure-e2e-${randomBytes(6).toString("hex")}`,
    deviceKey: `Obskure Dev Device ${tag}`,
    dispose() {
      deleteTpmKey(this.deviceKey);
      for (let i = 0; i < 20; i += 1) {
        try {
          rmSync(root, { recursive: true, force: true });
          return;
        } catch {
          // WebView2 helpers let go of their files a moment after the app exits.
          Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 500);
        }
      }
    },
  };
}

export function tpmKeys() {
  try {
    const out = execFileSync("certutil", ["-user", "-csp", TPM_PROVIDER, "-key"], { encoding: "utf8" });
    return out.split(/\r?\n/).map((l) => l.trim()).filter((l) => l.startsWith("Obskure"));
  } catch {
    return [];
  }
}

function deleteTpmKey(name) {
  if (!tpmKeys().includes(name)) return;
  execFileSync("certutil", ["-user", "-csp", TPM_PROVIDER, "-delkey", name], { stdio: "ignore" });
}

async function waitFor(check, what, timeout = 20_000) {
  const end = Date.now() + timeout;
  for (;;) {
    const value = await check().catch(() => undefined);
    if (value) return value;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

export function appEnv(profile, port) {
  const env = {
    ...process.env,
    OBSKURE_DATA_DIR: profile.dataDir,
    OBSKURE_TEST_DIR: profile.testDir,
    OBSKURE_PIPE: profile.pipe,
    OBSKURE_WINDOW: "offscreen",
  };
  if (port) env.OBSKURE_CDP_PORT = String(port);
  return env;
}

/// Starts a second copy for the same profile, as a double-click would. Returns its exit
/// code, which is 0 once it has handed over to the running one.
export function launchAgain(profile, args = []) {
  const run = spawnSync(APP_EXE, args, { env: appEnv(profile), timeout: 15_000, windowsHide: true });
  return run.status;
}

async function connect(port) {
  const endpoint = `http://127.0.0.1:${port}`;
  await waitFor(async () => (await fetch(`${endpoint}/json/version`)).ok, "the DevTools port");
  const browser = await chromium.connectOverCDP(endpoint);
  try {
    const page = await waitFor(async () => {
      for (const context of browser.contexts()) {
        const found = context.pages().find((p) => p.url().startsWith("http://tauri.localhost"));
        if (found) return found;
      }
    }, "the app page");
    await page.locator("#root > *").first().waitFor({ state: "attached", timeout: 20_000 });
    return { page, browser };
  } catch (error) {
    await browser.close().catch(() => {});
    throw error;
  }
}

/// The app page of an obskure.exe already listening on DevTools `port`, once it has rendered.
/// Locking replaces the app's WebView: `relink()` waits for the old one to end and returns
/// the page of the new one, which is also `page` from then on.
export async function connectApp(port) {
  const link = { ...(await connect(port)), port };
  link.relink = async (timeout = 15_000) => {
    const old = link.browser;
    await waitFor(async () => !old.isConnected(), "the old WebView to end", timeout);
    Object.assign(link, await connect(port));
    return link.page;
  };
  // Closing a DevTools connection to a WebView2 can wait forever.
  link.close = () => Promise.race([link.browser.close().catch(() => {}), new Promise((r) => setTimeout(r, 3000))]);
  return link;
}

/// Launches obskure.exe for `profile` and returns the page once the app has rendered.
export async function startApp(profile, { args = [], exe = APP_EXE, port } = {}) {
  if (!existsSync(exe)) throw new Error(`build the app first: ${exe}`);
  port ??= await freePort();
  const child = spawn(exe, args, {
    env: appEnv(profile, port),
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  let log = "";
  child.stdout.on("data", (d) => (log += d));
  child.stderr.on("data", (d) => (log += d));
  const exited = new Promise((resolve) => child.once("exit", resolve));
  let link;
  const stop = async () => {
    await link?.close();
    if (child.exitCode === null) {
      try {
        execFileSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" });
      } catch {}
    }
    await exited;
  };
  try {
    link = await connectApp(port);
    return Object.assign(link, { child, exited, stop, log: () => log });
  } catch (error) {
    await stop();
    throw new Error(`${error.message}\n${log}`);
  }
}

const INSTANCE_PS = `
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class ObskureInstance {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  public static uint Owner(string cls) {
    IntPtr h = FindWindowExW(new IntPtr(-3), IntPtr.Zero, cls, null);
    if (h == IntPtr.Zero) return 0;
    uint pid; GetWindowThreadProcessId(h, out pid);
    return pid;
  }
}
"@
[ObskureInstance]::Owner($args[0])
`;

/// The process id of the app running for `profile`, in a list, or an empty list. The app
/// and its WebView2 processes refuse to show their path or command line to anyone, so it
/// is found by the message window its single-instance claim makes (see instance.rs).
export function appPids(profile) {
  const cls = `dev.obskure.app.dev.${profile.tag}.window`;
  const out = execFileSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", `& {${INSTANCE_PS}} '${cls}'`], { encoding: "utf8" });
  const pid = Number(out.trim());
  return pid > 0 ? [pid] : [];
}

/// What the tray's Quit does, for a debug app under test, which has no tray.
export function quitApp(profile, exe = APP_EXE) {
  return spawnSync(exe, ["--quit"], { env: appEnv(profile), timeout: 15_000, windowsHide: true }).status;
}

export function kill(pid) {
  try {
    execFileSync("taskkill", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore" });
  } catch {}
}

const VISIBLE_PS = `
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class ObskureWin {
  public delegate bool Proc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(Proc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  public static string Find(uint want) {
    string found = "none";
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      var title = new StringBuilder(64); GetWindowText(h, title, 64);
      if (pid == want && title.ToString() == "Obskure") { found = IsWindowVisible(h) ? "visible" : "hidden"; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
[ObskureWin]::Find([uint32]$args[0])
`;

/// "visible", "hidden" or "none" for the app window of process `pid`.
export function windowState(pid) {
  return execFileSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", `& {${VISIBLE_PS}} ${pid}`], { encoding: "utf8" }).trim();
}
