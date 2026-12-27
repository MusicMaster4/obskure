/**
 * Builds what the Tauri bundle needs before the app itself compiles: the
 * extension, the UI and obskure-host. The host is copied to where
 * `bundle.externalBin` expects it. Independent steps run in parallel.
 *
 *   bun scripts/prepare.mjs [--release] [--no-ui]
 *
 * Tauri runs it from app/ (beforeBuildCommand, beforeDevCommand); by hand it
 * runs from anywhere. Under Tauri, TAURI_ENV_DEBUG decides the profile so the
 * host always matches the app (debug and release use different pipe names).
 */
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const HOST_CRATE = "obskure-host";

export function parseArgs(argv, env = process.env) {
  const args = { release: false, ui: true };
  for (const arg of argv) {
    if (arg === "--release") args.release = true;
    else if (arg === "--no-ui") args.ui = false;
    else throw new Error(`unknown argument: ${arg}`);
  }
  if (env.TAURI_ENV_DEBUG === "true") args.release = false;
  else if (env.TAURI_ENV_DEBUG === "false") args.release = true;
  return args;
}

/** Where cargo puts the host and where Tauri wants it, for one target triple. */
export function hostPaths({ root, targetDir, triple, hostTriple, release }) {
  const profile = release ? "release" : "debug";
  const exe = triple.includes("windows") ? ".exe" : "";
  const dir = triple === hostTriple ? path.join(targetDir, profile) : path.join(targetDir, triple, profile);
  return {
    built: path.join(dir, `${HOST_CRATE}${exe}`),
    bundled: path.join(root, "app", "src-tauri", "binaries", `${HOST_CRATE}-${triple}${exe}`),
  };
}

export function hostBuildArgs({ triple, hostTriple, release, locked }) {
  const args = ["build", "-p", HOST_CRATE];
  if (release) args.push("--release");
  if (triple !== hostTriple) args.push("--target", triple);
  if (locked) args.push("--locked");
  return args;
}

function capture(cmd, args) {
  const result = spawnSync(cmd, args, { cwd: ROOT, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (result.status !== 0) throw new Error(`${cmd} ${args.join(" ")} failed\n${result.stderr ?? ""}`.trim());
  return result.stdout;
}

export function cargoTargetDir() {
  return JSON.parse(capture("cargo", ["metadata", "--format-version", "1", "--no-deps"])).target_directory;
}

export function rustHostTriple() {
  const line = capture("rustc", ["-vV"]).split(/\r?\n/).find((l) => l.startsWith("host: "));
  if (!line) throw new Error("rustc -vV did not report a host triple");
  return line.slice("host: ".length).trim();
}

/** Runs one step with its output prefixed, so parallel logs stay readable. */
function run(label, cmd, args, cwd = ROOT) {
  return new Promise((resolve, reject) => {
    const started = Date.now();
    const child = spawn(cmd, args, { cwd, stdio: ["ignore", "pipe", "pipe"] });
    const relay = (stream, out) => {
      let rest = "";
      stream.setEncoding("utf8");
      stream.on("data", (chunk) => {
        const lines = (rest + chunk).split(/\r?\n/);
        rest = lines.pop();
        for (const line of lines) out.write(`[${label}] ${line}\n`);
      });
      stream.on("end", () => rest && out.write(`[${label}] ${rest}\n`));
    };
    relay(child.stdout, process.stdout);
    relay(child.stderr, process.stderr);
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) {
        console.log(`[${label}] done in ${((Date.now() - started) / 1000).toFixed(1)}s`);
        resolve();
      } else reject(new Error(`${label} failed with exit code ${code}`));
    });
  });
}

function requireFile(file, what) {
  if (!existsSync(file)) throw new Error(`${what} missing after build: ${file}`);
}

export async function prepare({ release, ui }, env = process.env) {
  const bun = process.execPath;
  const hostTriple = rustHostTriple();
  const triple = env.TAURI_ENV_TARGET_TRIPLE || hostTriple;
  const paths = hostPaths({ root: ROOT, targetDir: cargoTargetDir(), triple, hostTriple, release });

  const steps = [
    run("extension", bun, ["run", "build"], path.join(ROOT, "extension")).then(() =>
      requireFile(path.join(ROOT, "extension", "dist", "manifest.json"), "extension manifest"),
    ),
    run("host", "cargo", hostBuildArgs({ triple, hostTriple, release, locked: Boolean(env.CI) })).then(() => {
      requireFile(paths.built, "obskure-host");
      mkdirSync(path.dirname(paths.bundled), { recursive: true });
      copyFileSync(paths.built, paths.bundled);
      console.log(`[host] copied to ${path.relative(ROOT, paths.bundled)}`);
    }),
  ];
  if (ui) {
    steps.push(
      run("ui", bun, ["run", "build"], path.join(ROOT, "app")).then(() =>
        requireFile(path.join(ROOT, "app", "dist", "index.html"), "UI"),
      ),
    );
  }
  // Wait for every step so a failure never leaves a sibling build running.
  const results = await Promise.allSettled(steps);
  const failed = results.filter((r) => r.status === "rejected");
  if (failed.length > 0) throw new Error(failed.map((r) => r.reason.message).join("\n"));
  console.log(`prepared ${release ? "release" : "debug"} build for ${triple}`);
}

if (import.meta.main) {
  try {
    await prepare(parseArgs(process.argv.slice(2)));
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
