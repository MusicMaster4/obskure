import { describe, expect, test } from "bun:test";
import path from "node:path";

import { cargoTargetDir, hostBuildArgs, hostPaths, parseArgs, rustHostTriple } from "./prepare.mjs";

const WIN = "x86_64-pc-windows-msvc";

describe("prepare arguments", () => {
  test("debug by default, release on request", () => {
    expect(parseArgs([], {})).toEqual({ release: false, ui: true });
    expect(parseArgs(["--release", "--no-ui"], {})).toEqual({ release: true, ui: false });
  });

  test("under Tauri the app's profile wins, so host and app share a pipe name", () => {
    expect(parseArgs(["--release"], { TAURI_ENV_DEBUG: "true" }).release).toBe(false);
    expect(parseArgs([], { TAURI_ENV_DEBUG: "false" }).release).toBe(true);
  });

  test("unknown flags are refused", () => {
    expect(() => parseArgs(["--fast"], {})).toThrow();
  });
});

describe("host binary", () => {
  test("lands where bundle.externalBin expects it", () => {
    const p = hostPaths({ root: "/r", targetDir: "/t", triple: WIN, hostTriple: WIN, release: true });
    expect(p.built).toBe(path.join("/t", "release", "obskure-host.exe"));
    expect(p.bundled).toBe(path.join("/r", "app", "src-tauri", "binaries", `obskure-host-${WIN}.exe`));
  });

  test("a cross target builds into its own folder", () => {
    const p = hostPaths({ root: "/r", targetDir: "/t", triple: WIN, hostTriple: "x86_64-unknown-linux-gnu", release: false });
    expect(p.built).toBe(path.join("/t", WIN, "debug", "obskure-host.exe"));
    expect(hostBuildArgs({ triple: WIN, hostTriple: "x86_64-unknown-linux-gnu", release: false, locked: true })).toEqual([
      "build", "-p", "obskure-host", "--target", WIN, "--locked",
    ]);
  });

  test("a native release build", () => {
    expect(hostBuildArgs({ triple: WIN, hostTriple: WIN, release: true, locked: false })).toEqual(["build", "-p", "obskure-host", "--release"]);
  });

  test("the target folder and triple come from cargo and rustc", () => {
    expect(path.isAbsolute(cargoTargetDir())).toBe(true);
    expect(rustHostTriple()).toMatch(/^[\w]+-[\w]+-[\w]+/);
  });
});
