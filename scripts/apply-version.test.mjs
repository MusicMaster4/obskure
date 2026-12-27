import { afterAll, describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

import {
  applyVersion,
  cargoMembers,
  parseArgs,
  withLockVersions,
  withPathDependencyVersions,
  withTableVersion,
} from "./apply-version.mjs";

const ROOT = path.resolve(import.meta.dir, "..");
const temps = [];
afterAll(() => {
  for (const dir of temps) rmSync(dir, { recursive: true, force: true });
});

describe("arguments", () => {
  test("the channel is implied by the version", () => {
    expect(parseArgs(["--version", "1.2.3"]).channel).toBe("stable");
    expect(parseArgs(["--version", "1.2.3-testing.4"]).channel).toBe("testing");
  });

  test("an explicit channel must agree", () => {
    expect(parseArgs(["--version", "1.2.3-testing.4", "--channel", "testing"]).channel).toBe("testing");
    expect(() => parseArgs(["--version", "1.2.3", "--channel", "testing"])).toThrow();
  });

  test("a missing or malformed version is refused", () => {
    expect(() => parseArgs([])).toThrow();
    expect(() => parseArgs(["--version", "v1.2.3"])).toThrow();
    expect(() => parseArgs(["--version", "1.2"])).toThrow();
    expect(() => parseArgs(["--version"])).toThrow();
    expect(() => parseArgs(["--bogus", "1"])).toThrow();
  });
});

describe("TOML and lock edits", () => {
  const workspace = [
    "[workspace]",
    'members = ["a"]',
    "",
    "[workspace.package]",
    'version = "0.1.0"',
    'edition = "2021"',
    "",
    "[profile.release]",
    'version = "not this one"',
    "",
  ].join("\n");

  test("only the version of the named table moves", () => {
    const next = withTableVersion(workspace, "workspace.package", "1.2.3");
    expect(next).toContain('[workspace.package]\nversion = "1.2.3"');
    expect(next).toContain('version = "not this one"');
    expect(next.split("\n")).toHaveLength(workspace.split("\n").length);
  });

  test("CRLF files keep their line endings", () => {
    const next = withTableVersion(workspace.replaceAll("\n", "\r\n"), "workspace.package", "1.2.3");
    expect(next).toContain('[workspace.package]\r\nversion = "1.2.3"\r\n');
  });

  test("a table without a version is an error", () => {
    expect(() => withTableVersion("[workspace]\nmembers = []\n", "workspace.package", "1.0.0")).toThrow();
  });

  test("path dependencies on our crates follow the version, nothing else does", () => {
    const toml = [
      "[dependencies]",
      'obskure-core = { version = "0.1.0", path = "../core" }',
      'obskure-bridge = { path = "../bridge", version = "0.1.0", features = ["x"] }',
      'obskure-thing = { version = "0.1.0" }',
      'serde = { version = "1.0.230", features = ["derive"] }',
      "",
      "[target.'cfg(windows)'.dependencies.obskure-host]",
      'version = "0.1.0"',
      'path = "../host"',
      "",
      "[dependencies.sha2]",
      'version = "0.11.3"',
      "",
    ].join("\n");
    const next = withPathDependencyVersions(toml, ["obskure-core", "obskure-bridge", "obskure-host", "obskure-thing"], "2.0.0-testing.1");
    expect(next).toContain('obskure-core = { version = "2.0.0-testing.1", path = "../core" }');
    expect(next).toContain('obskure-bridge = { path = "../bridge", version = "2.0.0-testing.1", features = ["x"] }');
    expect(next).toContain('obskure-thing = { version = "0.1.0" }');
    expect(next).toContain('serde = { version = "1.0.230"');
    expect(next).toContain('dependencies.obskure-host]\nversion = "2.0.0-testing.1"');
    expect(next).toContain('[dependencies.sha2]\nversion = "0.11.3"');
  });

  test("Cargo.lock: only the named entries move, and a missing one is an error", () => {
    const lock = '[[package]]\nname = "obskure"\nversion = "0.1.0"\n\n[[package]]\nname = "obskure-core"\nversion = "0.1.0"\n\n[[package]]\nname = "obskure-cored"\nversion = "0.1.0"\n';
    const next = withLockVersions(lock, ["obskure", "obskure-core"], "1.0.0");
    expect(next).toContain('name = "obskure"\nversion = "1.0.0"');
    expect(next).toContain('name = "obskure-core"\nversion = "1.0.0"');
    expect(next).toContain('name = "obskure-cored"\nversion = "0.1.0"');
    expect(() => withLockVersions(lock, ["obskure-host"], "1.0.0")).toThrow();
  });
});

/** A copy of every file apply-version touches, plus stub targets so cargo can resolve. */
function copyWorkspace() {
  const dir = mkdtempSync(path.join(tmpdir(), "obskure-apply-"));
  temps.push(dir);
  for (const file of ["package.json", "Cargo.toml", "Cargo.lock", "app/package.json", "app/src-tauri/tauri.conf.json"]) {
    mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
    cpSync(path.join(ROOT, file), path.join(dir, file));
  }
  for (const ws of ["extension", ...readdirSync(path.join(ROOT, "packages")).map((p) => `packages/${p}`)]) {
    if (!existsSync(path.join(ROOT, ws, "package.json"))) continue;
    mkdirSync(path.join(dir, ws), { recursive: true });
    cpSync(path.join(ROOT, ws, "package.json"), path.join(dir, ws, "package.json"));
  }
  for (const member of cargoMembers(ROOT)) {
    mkdirSync(path.join(dir, member.dir, "src"), { recursive: true });
    cpSync(path.join(ROOT, member.dir, "Cargo.toml"), path.join(dir, member.dir, "Cargo.toml"));
    writeFileSync(path.join(dir, member.dir, "src", "lib.rs"), "");
    writeFileSync(path.join(dir, member.dir, "src", "main.rs"), "fn main() {}\n");
    if (existsSync(path.join(ROOT, member.dir, "build.rs"))) writeFileSync(path.join(dir, member.dir, "build.rs"), "fn main() {}\n");
  }
  return dir;
}

describe("stamping the real workspace", () => {
  test("every version moves and cargo still resolves with --locked", () => {
    const dir = copyWorkspace();
    const touched = applyVersion(dir, "1.0.4-testing.2");
    expect(touched).toContain("app/src-tauri/tauri.conf.json");
    expect(touched).toContain("Cargo.lock");

    for (const file of touched.filter((f) => f.endsWith("package.json"))) {
      expect(JSON.parse(readFileSync(path.join(dir, file), "utf8")).version).toBe("1.0.4-testing.2");
    }
    const config = JSON.parse(readFileSync(path.join(dir, "app/src-tauri/tauri.conf.json"), "utf8"));
    expect(config.version).toBe("1.0.4-testing.2");
    expect(config.identifier).toBe("dev.obskure.app");
    // The extension build turns this into its manifest version.
    expect(touched).toContain("extension/package.json");

    const env = { ...process.env, CARGO_TARGET_DIR: path.join(dir, "target") };
    if (!process.env.CI) env.CARGO_NET_OFFLINE = "true";
    const result = spawnSync("cargo", ["metadata", "--locked", "--format-version", "1"], { cwd: dir, env, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
    // The message first, so a failure says why.
    if (result.status !== 0) throw new Error(result.stderr);
    const ours = JSON.parse(result.stdout).packages.filter((p) => p.source === null);
    expect(ours.length).toBe(cargoMembers(ROOT).length);
    for (const p of ours) expect(p.version).toBe("1.0.4-testing.2");
  }, 60_000);

  test("an extension outside the workspaces is an error rather than a silent skip", () => {
    const dir = copyWorkspace();
    const pkg = JSON.parse(readFileSync(path.join(dir, "package.json"), "utf8"));
    writeFileSync(path.join(dir, "package.json"), JSON.stringify({ ...pkg, workspaces: ["app", "packages/*"] }));
    expect(() => applyVersion(dir, "1.0.0")).toThrow(/extension/);
  });
});
