/** Native Java, ZXing Core for offline QR scans. Only the publish job signs. */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import os from "node:os";
import { parseVersion, formatVersion } from "./lib/version.mjs";

export function androidVersion(version) {
  const v = parseVersion(version);
  if (!v || formatVersion(v) !== version || v.minor > 99 || v.patch > 99 || v.iteration > 999)
    throw new Error("Invalid Android version");
  const code = (v.major * 10000 + v.minor * 100 + v.patch) * 1000 + v.iteration;
  if (code < 1 || code > 2100000000) throw new Error("Android versionCode out of range");
  const testing = v.channel === "testing";
  return {
    code, testing, id: testing ? "dev.obskure.phone.testing" : "dev.obskure.phone",
    asset: testing ? "obskure-testing.apk" : "obskure.apk",
    route: testing ? "download/channel-testing" : "latest/download",
  };
}

// Fetch only at build time. Check cached files too, before javac or D8 sees them.
function zxing() {
  const name = "core-3.5.3.jar";
  const jar = path.resolve("target/android/deps", name);
  const expected = "8d8064c1636fdaef7189dd9055c7d59950a8940a12f2293956446ec3c109fd82";
  if (!existsSync(jar)) {
    const data = execFileSync(process.platform === "win32" ? "curl.exe" : "curl",
      ["-q", "-fsS", "--retry", "3", "--max-time", "60", "https://repo.maven.apache.org/maven2/com/google/zxing/core/3.5.3/" + name],
      { windowsHide: true });
    if (createHash("sha256").update(data).digest("hex") !== expected) throw new Error("ZXing download mismatch");
    mkdirSync(path.dirname(jar), { recursive: true });
    writeFileSync(jar, data);
  }
  if (createHash("sha256").update(readFileSync(jar)).digest("hex") !== expected) throw new Error("ZXing cache mismatch");
  return jar;
}

export function build(version, output) {
  const { code, testing, id, route, asset } = androidVersion(version);
  const scanner = zxing();
  const sdk = process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT || path.join(process.env.LOCALAPPDATA, "Android", "Sdk");
  const tools = path.join(sdk, "build-tools", "36.0.0");
  const android = path.join(sdk, "platforms", "android-35", "android.jar");
  const dir = mkdtempSync(path.join(os.tmpdir(), "obskure-apk-"));
  const local = (file) => path.join(dir, file);
  const run = (file, ...args) => execFileSync(file, args, { cwd: dir, stdio: "inherit", windowsHide: true });
  const tool = (name) => path.join(tools, name + (process.platform === "win32" ? ".exe" : ""));
  try {
    const manifest = readFileSync("android/AndroidManifest.xml", "utf8")
      .replace('package="dev.obskure.phone"', 'package="' + id + '"')
      .replace('android:label="Obskure"', testing ? 'android:label="Obskure Beta"' : 'android:label="Obskure"');
    writeFileSync(local("AndroidManifest.xml"), manifest);
    const tokens = readFileSync("packages/ui/src/tokens.css", "utf8");
    const colors = [...tokens.matchAll(/--([a-z-]+): #([0-9a-f]{6});/g)]
      .map(([, name, value]) => "static final int " + name.replaceAll("-", "_").toUpperCase() + " = 0xff" + value + ";");
    writeFileSync(local("Build.java"), [
      "package dev.obskure.phone;", "final class Build {", ...colors,
      'static final String VERSION = "' + version + '";',
      'static final String APK = "https://github.com/MusicMaster4/obskure/releases/' + route + '/' + asset + '";', "}",
    ].join("\n"));
    mkdirSync(local("res/drawable-nodpi"), { recursive: true });
    copyFileSync("app/src-tauri/icons/icon.png", local("res/drawable-nodpi/moon.png"));
    run(tool("aapt2"), "compile", "--dir", "res", "-o", "compiled.zip");
    run(tool("aapt2"), "link", "-o", "base.apk", "--manifest", "AndroidManifest.xml", "-I", android,
      "--version-name", version, "--version-code", String(code), "-A", path.resolve("android/assets"), "compiled.zip");
    const sources = readdirSync("android/src").filter((file) => file.endsWith(".java")).map((file) => path.resolve("android/src", file));
    run("javac", "-encoding", "UTF-8", "--release", "11", "-classpath", [android, scanner].join(path.delimiter), "-d", "classes", "Build.java", ...sources);
    run("jar", "cf", "input.jar", "-C", "classes", ".");
    run("java", "-cp", path.join(tools, "lib/d8.jar"), "com.android.tools.r8.D8", "--release", "--lib", android,
      "--min-api", "30", "--output", ".", "input.jar", scanner);
    run(tool("aapt"), "add", "base.apk", "classes.dex");
    mkdirSync(path.dirname(output), { recursive: true });
    run(tool("zipalign"), "-f", "4", "base.apk", path.resolve(output));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (import.meta.main) build(process.argv[2] || "0.1.0", process.argv[3] || "target/android/unsigned.apk");
