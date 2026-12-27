/**
 * Exercises app/src-tauri/windows/hooks.nsh with a real makensis, a real
 * running host process and a throwaway HKCU key. Windows only, and opt in
 * (OBSKURE_NSIS_TEST=1) because it starts processes and writes the registry.
 * MAKENSIS overrides where makensis.exe is looked up.
 */
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const ROOT = path.resolve(import.meta.dir, "..");
const HOOKS = path.join(ROOT, "app", "src-tauri", "windows", "hooks.nsh");
const HARNESS = path.join(ROOT, "scripts", "nsis", "hooks-harness.nsi");
const TEST_KEY = "HKCU\\Software\\ObskureHooksTest";
const BROWSERS = ["Google\\Chrome", "Microsoft\\Edge", "BraveSoftware\\Brave-Browser", "Chromium", "Vivaldi"];
const EXTENSION_ID = "hjeamaeppfbienbpfalmjlajogcadadp";

/** The copy the Tauri CLI downloads. Newer versions put the NSIS version in the folder name. */
function tauriMakensis() {
  const root = path.join(process.env.LOCALAPPDATA ?? "", "tauri");
  const found = (existsSync(root) ? readdirSync(root) : [])
    .filter((name) => /^NSIS(-[\d.]+)?$/.test(name))
    .sort((a, b) => b.localeCompare(a, "en", { numeric: true }))
    .map((name) => path.join(root, name, "Bin", "makensis.exe"));
  return found.find((file) => existsSync(file)) ?? path.join(root, "NSIS", "Bin", "makensis.exe");
}

const makensis = process.env.MAKENSIS ?? tauriMakensis();
const csc = path.join(process.env.WINDIR ?? "C:\\Windows", "Microsoft.NET", "Framework64", "v4.0.30319", "csc.exe");
const enabled = process.platform === "win32" && process.env.OBSKURE_NSIS_TEST === "1";

let work;
let harness;
let sleeper;
const pids = new Set();

function run(cmd, args, options = {}) {
  return spawnSync(cmd, args, { encoding: "utf8", windowsHide: true, ...options });
}

function alive(pid) {
  return run("tasklist", ["/FI", `PID eq ${pid}`, "/NH", "/FO", "CSV"]).stdout.includes(`"${pid}"`);
}

async function waitFor(check, ms = 5000) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    if (check()) return true;
    await Bun.sleep(100);
  }
  return check();
}

/**
 * Starts the host the way Chrome does: cmd.exe with redirected stdio, in a new
 * hidden console. WMI creates it outside the test runner's process tree; a
 * host started under bun is only stopped after Restart Manager's 30 s timeout.
 */
async function startHost(exe) {
  const pidFile = path.join(path.dirname(exe), "host.pid");
  rmSync(pidFile, { force: true });
  const commandLine = `cmd.exe /d /s /c ""${exe}" chrome-extension://${EXTENSION_ID}/ < NUL > NUL"`.replaceAll("'", "''");
  const script = [
    "$ProgressPreference = 'SilentlyContinue'",
    "$startup = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ ShowWindow = [uint16]0 }",
    `$r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = '${commandLine}'; ProcessStartupInformation = $startup }`,
    "exit $r.ReturnValue",
  ].join("; ");
  const started = run("powershell.exe", ["-NoProfile", "-NonInteractive", "-EncodedCommand", Buffer.from(script, "utf16le").toString("base64")]);
  expect(started.status).toBe(0);
  expect(await waitFor(() => existsSync(pidFile) && readFileSync(pidFile, "utf8").trim() !== "")).toBe(true);
  const pid = Number(readFileSync(pidFile, "utf8").trim());
  pids.add(pid);
  expect(alive(pid)).toBe(true);
  return pid;
}

function step(dir, name, extra = []) {
  const result = run(harness, ["/S", `/DIR=${dir}`, `/STEP=${name}`, ...extra]);
  expect(result.status).toBe(0);
  return readFileSync(path.join(dir, "hooks.log"), "utf8");
}

function regValue(key) {
  const result = run("reg", ["query", key, "/ve"]);
  if (result.status !== 0) return null;
  return /REG_SZ\s+(.*)/.exec(result.stdout)?.[1].trim() ?? "";
}

/** A folder shaped like C:\Program Files\Obskure after an install. */
function installFolder(name) {
  const dir = path.join(work, name);
  mkdirSync(path.join(dir, "extension", "assets"), { recursive: true });
  writeFileSync(path.join(dir, "obskure.exe"), "not really an app");
  copyFileSync(path.join(ROOT, "app", "src-tauri", "windows", "com.obskure.host.json"), path.join(dir, "com.obskure.host.json"));
  writeFileSync(path.join(dir, "extension", "manifest.json"), "{}");
  writeFileSync(path.join(dir, "extension", "assets", "left-by-an-older-version.js"), "");
  copyFileSync(sleeper, path.join(dir, "obskure-host.exe"));
  return dir;
}

describe.skipIf(!enabled)("NSIS hooks", () => {
  beforeAll(() => {
    expect(existsSync(makensis)).toBe(true);
    work = mkdtempSync(path.join(tmpdir(), "obskure-hooks-"));
    harness = path.join(work, "harness.exe");
    const compiled = run(makensis, ["/V2", `/DHOOKS=${HOOKS}`, `/DOUT=${harness}`, HARNESS]);
    if (compiled.status !== 0) throw new Error(`makensis failed\n${compiled.stdout}\n${compiled.stderr}`);
    // A console program that records its pid and waits, like the real host.
    const source = path.join(work, "sleeper.cs");
    writeFileSync(
      source,
      'class P { static void Main() { System.IO.File.WriteAllText(System.IO.Path.Combine(System.AppDomain.CurrentDomain.BaseDirectory, "host.pid"), System.Diagnostics.Process.GetCurrentProcess().Id.ToString()); System.Threading.Thread.Sleep(120000); } }',
    );
    sleeper = path.join(work, "sleeper.exe");
    const built = run(csc, ["/nologo", "/target:exe", `/out:${sleeper}`, source]);
    if (built.status !== 0) throw new Error(`csc failed\n${built.stdout}`);
    run("reg", ["delete", TEST_KEY, "/f"]);
  }, 60_000);

  afterAll(() => {
    for (const pid of pids) if (alive(pid)) run("taskkill", ["/F", "/PID", String(pid)]);
    run("reg", ["delete", TEST_KEY, "/f"]);
    if (work) rmSync(work, { recursive: true, force: true });
  });

  test("the hooks compile with every macro inserted twice (installer and uninstaller)", () => {
    expect(existsSync(harness)).toBe(true);
  });

  test("before install: the app is closed first, then a running host is stopped and moved aside", async () => {
    const dir = installFolder("update");
    const pid = await startHost(path.join(dir, "obskure-host.exe"));
    writeFileSync(path.join(dir, "obskure-host.1.old"), "left by an earlier update");
    const log = step(dir, "preinstall");
    expect(log.indexOf("close-app")).toBeGreaterThanOrEqual(0);
    expect(log).toContain(`close-app ${dir}\\obskure.exe`);
    expect(await waitFor(() => !alive(pid))).toBe(true);
    expect(existsSync(path.join(dir, "obskure-host.exe"))).toBe(false);
    expect(readdirSync(dir).filter((f) => f.endsWith(".old"))).toEqual([]);
  }, 30_000);

  test("a host started again from the renamed file is found and stopped by that name", async () => {
    const dir = installFolder("renamed");
    const pid = await startHost(path.join(dir, "obskure-host.exe"));
    const moved = path.join(dir, "obskure-host.77.old");
    renameSync(path.join(dir, "obskure-host.exe"), moved);
    expect(alive(pid)).toBe(true);
    const log = step(dir, "shutdown", [`/FILE=${moved}`]);
    expect(log).toContain("shutdown 0");
    expect(await waitFor(() => !alive(pid))).toBe(true);
  }, 30_000);

  test("a first install with no host is a no-op", () => {
    const dir = installFolder("fresh");
    rmSync(path.join(dir, "obskure-host.exe"));
    expect(step(dir, "preinstall")).toContain("done preinstall");
  });

  test("after install: every browser finds the manifest in both registry views", () => {
    const dir = installFolder("register");
    step(dir, "postinstall");
    for (const browser of BROWSERS) {
      expect(regValue(`${TEST_KEY}\\${browser}\\NativeMessagingHosts\\com.obskure.host`)).toBe(`${dir}\\com.obskure.host.json`);
    }
  });

  test("uninstall stops the host, removes our keys and the extension folder, keeps foreign keys", async () => {
    const dir = installFolder("uninstall");
    step(dir, "postinstall");
    const foreign = `${TEST_KEY}\\Chromium\\NativeMessagingHosts\\com.obskure.host`;
    run("reg", ["add", foreign, "/ve", "/d", "C:\\Elsewhere\\com.obskure.host.json", "/f"]);
    step(dir, "uninstaller");
    const pid = await startHost(path.join(dir, "obskure-host.exe"));

    const result = run(path.join(dir, "uninstall.exe"), ["/S", `_?=${dir}`]);
    expect(result.status).toBe(0);
    const log = readFileSync(path.join(dir, "hooks.log"), "utf8");
    expect(log).toContain("done uninstall");
    expect(log).toContain(`close-app ${dir}\\obskure.exe`);
    expect(await waitFor(() => !alive(pid))).toBe(true);
    expect(existsSync(path.join(dir, "obskure-host.exe"))).toBe(false);
    expect(existsSync(path.join(dir, "extension"))).toBe(false);
    for (const browser of BROWSERS.filter((b) => b !== "Chromium")) {
      expect(regValue(`${TEST_KEY}\\${browser}\\NativeMessagingHosts\\com.obskure.host`)).toBeNull();
      expect(run("reg", ["query", `${TEST_KEY}\\${browser}\\NativeMessagingHosts`]).status).not.toBe(0);
    }
    expect(regValue(foreign)).toBe("C:\\Elsewhere\\com.obskure.host.json");
  }, 30_000);

  test("uninstalling a folder that is not ours leaves its extension folder alone", () => {
    const dir = installFolder("stranger");
    rmSync(path.join(dir, "com.obskure.host.json"));
    step(dir, "uninstaller");
    expect(run(path.join(dir, "uninstall.exe"), ["/S", `_?=${dir}`]).status).toBe(0);
    expect(existsSync(path.join(dir, "extension", "assets", "left-by-an-older-version.js"))).toBe(true);
  }, 30_000);
});

describe("hooks.nsh, read as text", () => {
  const text = readFileSync(HOOKS, "utf8");

  test("never deletes anything under the user's app data, where the vault lives", () => {
    expect(text).not.toMatch(/\$(?:APPDATA|LOCALAPPDATA)/);
    expect(text).not.toMatch(/vault\.obsk|\*\.obsk\b/i);
  });

  test("registers in HKLM for every supported browser", () => {
    expect(text).toContain("!define /ifndef OBSKURE_REG_ROOT HKLM");
    for (const browser of BROWSERS) expect(text).toContain(`"${browser}"`);
    expect(text).toContain("SetRegView 32");
    expect(text).toMatch(/SetRegView 64\s*\n\s*!insertmacro ObskureForEachBrowser/);
  });

  test("the host manifest allows only our extension, by relative path", () => {
    const manifest = JSON.parse(readFileSync(path.join(ROOT, "app", "src-tauri", "windows", "com.obskure.host.json"), "utf8"));
    expect(manifest).toEqual({
      name: "com.obskure.host",
      description: "Obskure",
      path: "obskure-host.exe",
      type: "stdio",
      allowed_origins: [`chrome-extension://${EXTENSION_ID}/`],
    });
  });
});
