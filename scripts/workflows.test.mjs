import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";

import { HOST_CRATE } from "./prepare.mjs";
import { channelForBranch } from "./lib/version.mjs";

const ROOT = path.resolve(import.meta.dir, "..");
const read = (file) => readFileSync(path.join(ROOT, file), "utf8");
const releaseText = read(".github/workflows/release.yml");
const ciText = read(".github/workflows/ci.yml");
const release = Bun.YAML.parse(releaseText);
const ci = Bun.YAML.parse(ciText);
const config = JSON.parse(read("app/src-tauri/tauri.conf.json"));

const steps = (job) => job.steps ?? [];
const runs = (job) => steps(job).filter((s) => typeof s.run === "string");
const stepNamed = (job, name) => steps(job).find((s) => s.name === name);
const indexOf = (job, predicate) => steps(job).findIndex(predicate);

describe("release triggers", () => {
  test("only main and testing pushes or a manual run start a release", () => {
    expect(Object.keys(release.on).sort()).toEqual(["push", "workflow_dispatch"]);
    expect(release.on.push.branches).toEqual(["main", "testing"]);
    expect(release.on.push.tags).toBeUndefined();
    for (const branch of release.on.push.branches) expect(channelForBranch(branch)).not.toBeNull();
  });

  test("a manual run still has to be on a release branch", () => {
    const step = stepNamed(release.jobs.check, "Resolve the version");
    expect(step.run).toContain('--branch "$GITHUB_REF_NAME"');
  });

  test("runs on one branch queue instead of racing for a version", () => {
    expect(release.concurrency.group).toContain("github.ref");
    expect(release.concurrency["cancel-in-progress"]).toBe(false);
  });
});

describe("least privilege", () => {
  test("nothing is granted by default; only publishing may write", () => {
    expect(release.permissions).toEqual({});
    expect(ci.permissions).toEqual({});
    expect(release.jobs.check.permissions).toEqual({ contents: "read" });
    expect(release.jobs["windows-checks"].permissions).toEqual({ contents: "read" });
    expect(release.jobs.windows.permissions).toEqual({ contents: "read" });
    expect(release.jobs.publish.permissions).toEqual({ contents: "write" });
    for (const job of Object.values(ci.jobs)) expect(job.permissions).toEqual({ contents: "read" });
  });

  test("secrets reach only the signing step of the publish job", () => {
    for (const [name, job] of Object.entries(release.jobs)) {
      const withSecrets = steps(job).filter((s) => JSON.stringify(s).includes("secrets."));
      if (name === "publish") expect(withSecrets.map((s) => s.name)).toEqual(["Sign Android", "Write and sign release.json"]);
      else expect(withSecrets).toEqual([]);
    }
    expect(ciText).not.toContain("secrets.");
    expect(JSON.stringify(release.env)).not.toContain("secrets.");
  });

  test("checkouts never keep the token around", () => {
    for (const workflow of [release, ci]) {
      for (const job of Object.values(workflow.jobs)) {
        for (const step of steps(job).filter((s) => s.uses?.startsWith("actions/checkout@"))) {
          expect(step.with["persist-credentials"]).toBe(false);
        }
      }
    }
  });

  test("every action is pinned to a full commit", () => {
    for (const text of [releaseText, ciText]) {
      const uses = [...text.matchAll(/uses:\s*(\S+)(.*)/g)];
      expect(uses.length).toBeGreaterThan(5);
      for (const [, ref, comment] of uses) {
        expect(ref).toMatch(/^[\w.-]+\/[\w.-]+@[0-9a-f]{40}$/);
        expect(comment).toMatch(/#\s*\S+/);
      }
    }
  });

  test("every job has a time limit", () => {
    for (const workflow of [release, ci]) for (const job of Object.values(workflow.jobs)) expect(job["timeout-minutes"]).toBeGreaterThan(0);
  });
});

describe("lean jobs", () => {
  test("release: one Ubuntu job, Windows checks beside the Windows build, one short publish job", () => {
    expect(Object.keys(release.jobs)).toEqual(["check", "windows-checks", "windows", "publish"]);
    expect(release.jobs["windows-checks"].needs).toBe("check");
    expect(release.jobs.windows.needs).toBe("check");
    expect(release.jobs.check["runs-on"]).toBe("ubuntu-latest");
    expect(release.jobs.windows["runs-on"]).toBe("windows-latest");
    expect(release.jobs.publish["runs-on"]).toBe("ubuntu-latest");
    expect(release.jobs.publish["timeout-minutes"]).toBeLessThanOrEqual(15);
  });

  test("CI runs for pull requests and by hand only", () => {
    expect(Object.keys(ci.on).sort()).toEqual(["pull_request", "workflow_dispatch"]);
  });

  test("dependencies are cached", () => {
    for (const workflow of [release, ci]) {
      for (const [name, job] of Object.entries(workflow.jobs)) {
        if (name === "publish") continue;
        expect(steps(job).some((s) => s.uses?.startsWith("Swatinem/rust-cache@"))).toBe(true);
        expect(steps(job).some((s) => s.uses?.startsWith("actions/cache@") && String(s.with.path).includes(".bun/install/cache"))).toBe(true);
      }
    }
  });

  test("pull requests only restore the Windows Rust cache that releases save", () => {
    const cache = steps(ci.jobs.windows).find((s) => s.uses?.startsWith("Swatinem/rust-cache@"));
    expect(cache.with["save-if"]).toBe(false);
    const releaseCache = steps(release.jobs["windows-checks"]).find((s) => s.uses?.startsWith("Swatinem/rust-cache@"));
    expect(cache.with["shared-key"]).toBe(releaseCache.with["shared-key"]);
  });
});

describe("checks", () => {
  for (const [label, workflow] of [["release", release], ["ci", ci]]) {
    test(`${label}: the guard runs on built UI and extension code`, () => {
      const job = workflow.jobs.check;
      const guard = indexOf(job, (s) => s.run?.includes("scripts/guard.mjs"));
      const build = indexOf(job, (s) => s.run?.includes("--cwd app build") && s.run?.includes("--cwd extension build"));
      expect(guard).toBeGreaterThan(build);
      expect(build).toBeGreaterThanOrEqual(0);
      expect(steps(job)[guard].run).toContain("--require-dist");
      expect(steps(job)[guard].run).not.toContain("--web");
    });

    test(`${label}: typecheck, unit tests, core tests, clippy and cargo test`, () => {
      const linux = runs(workflow.jobs.check).map((s) => s.run).join("\n");
      expect(linux).toContain("bun run typecheck");
      expect(linux).toContain("bun test");
      expect(linux).toContain("cargo test --locked -p obskure-core");
      const windows = runs(workflow.jobs["windows-checks"] ?? workflow.jobs.windows).map((s) => s.run).join("\n");
      // Without the feature, cargo silently leaves out the app's session and pipe tests.
      const feature = "--features obskure/test-support";
      expect(windows).toContain(`cargo clippy --locked --workspace --all-targets ${feature} -- -D warnings`);
      expect(windows).toMatch(new RegExp(`cargo test --locked --workspace .*${feature}`));
      expect(windows).toContain("scripts/prepare.mjs");
    });
  }

  test("the release build stamps the version before anything compiles", () => {
    for (const job of [release.jobs.check, release.jobs["windows-checks"], release.jobs.windows]) {
      const apply = indexOf(job, (s) => s.run?.includes("scripts/apply-version.mjs"));
      const firstCargo = indexOf(job, (s) => /cargo |prepare\.mjs|tauri build|--cwd app build/.test(s.run ?? ""));
      expect(apply).toBeGreaterThanOrEqual(0);
      expect(apply).toBeLessThan(firstCargo);
    }
  });

  test("the Windows job builds the NSIS installer, tests the hooks and ships the extension it bundled", () => {
    const text = runs(release.jobs.windows).map((s) => s.run).join("\n");
    expect(text).toContain("tauri build --bundles nsis -- --locked");
    expect(stepNamed(release.jobs.windows, "Test the installer hooks").env.OBSKURE_NSIS_TEST).toBe("1");
    expect(text).toContain('pack-extension.mjs --expect-version "$VERSION" extension/dist release-assets/obskure-extension.zip');
    expect(text).toContain('INSTALLER="target/release/bundle/nsis/Obskure_${VERSION}_x64-setup.exe"');
  });
});

describe("publishing", () => {
  const publish = release.jobs.publish;

  test("only after every check and the build, and only when asked to", () => {
    expect(publish.needs).toEqual(["check", "windows-checks", "windows"]);
    expect(publish.if).toBe("needs.check.outputs.publish == 'true'");
  });

  test("checks both Android builds and signs only in publish", () => {
    for (const workflow of [ci, release]) {
      const step = stepNamed(workflow.jobs.check, "Build Android");
      expect(step.run).toContain("scripts/android.mjs");
      expect(step.run).toContain("WireTest");
      expect(step.run).toContain("$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager");
      expect(step.run).not.toMatch(/^\s*sdkmanager /m);
    }
    expect(stepNamed(release.jobs.check, "Build Android").run).toContain("steps.version.outputs.version");
    const sign = stepNamed(publish, "Sign Android");
    expect(Object.keys(sign.env).sort()).toEqual(["ANDROID_KEYSTORE", "ANDROID_STORE_PASSWORD"]);
    expect(sign.run).toContain("verify --print-certs");
    expect(stepNamed(publish, "Write and sign release.json").run).toContain("--apk");
    expect(stepNamed(publish, "Point the beta channel at this release").run).toContain("obskure-testing.apk");
  });

  test("signs with the key the app trusts and nothing else", () => {
    const step = stepNamed(publish, "Write and sign release.json");
    expect(step.run).toContain("release-manifest.mjs");
    expect(step.run).toContain("--sign");
    expect(step.run).not.toContain("--public-key");
    expect(Object.keys(step.env).sort()).toEqual(["TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"]);
  });

  test("a draft first, checked, published last", () => {
    const draft = indexOf(publish, (s) => s.name === "Upload everything to a draft");
    const check = indexOf(publish, (s) => s.name === "Check the draft before anyone can see it");
    const stable = indexOf(publish, (s) => s.name === "Publish the stable release");
    const beta = indexOf(publish, (s) => s.name === "Publish the beta release");
    const pointer = indexOf(publish, (s) => s.name === "Point the beta channel at this release");
    expect(draft).toBeGreaterThan(indexOf(publish, (s) => s.name === "Write and sign release.json"));
    expect(check).toBeGreaterThan(draft);
    expect(Math.min(stable, beta)).toBeGreaterThan(check);
    expect(pointer).toBeGreaterThan(beta);
    const create = steps(publish)[draft].run.split("\n").filter((l) => l.includes("gh release create"));
    expect(create).toHaveLength(2);
    for (const line of create) expect(line).toContain("--draft");
  });

  test("stable becomes Latest; a beta is a prerelease and never Latest", () => {
    const stable = stepNamed(publish, "Publish the stable release");
    expect(stable.if).toContain("'stable'");
    expect(stable.run).toContain("--draft=false --latest");
    expect(stable.run).not.toContain("--prerelease");
    const beta = stepNamed(publish, "Publish the beta release");
    expect(beta.if).toContain("'testing'");
    expect(beta.run).toContain("--draft=false --prerelease --latest=false");
  });

  test("the beta channel release carries the manifest, its signature and a fixed-name installer", () => {
    expect(release.env.BETA_TAG).toBe("channel-testing");
    expect(release.env.BETA_INSTALLER).toBe("obskure-testing-setup.exe");
    const step = stepNamed(publish, "Point the beta channel at this release");
    expect(step.if).toContain("'testing'");
    expect(step.run).toContain('--prerelease --latest=false --target "$GITHUB_SHA"');
    const uploads = step.run.split("\n").filter((l) => l.includes("gh release upload"));
    expect(uploads[0]).toContain('"release-assets/$BETA_INSTALLER"');
    expect(uploads[1]).toContain("release-assets/release.json release-assets/release.json.sig");
    for (const line of uploads) expect(line).toContain("--clobber");
  });
});

describe("bundle configuration", () => {
  test("per-machine NSIS with our hooks, no updater artifacts", () => {
    expect(config.bundle.targets).toEqual(["nsis"]);
    expect(config.bundle.createUpdaterArtifacts).toBe(false);
    expect(config.plugins?.updater).toBeUndefined();
    expect(config.bundle.windows.nsis.installMode).toBe("perMachine");
    expect(existsSync(path.join(ROOT, "app", "src-tauri", config.bundle.windows.nsis.installerHooks))).toBe(true);
  });

  test("ships the host, its manifest and the extension where docs/ARCHITECTURE.md says", () => {
    expect(config.bundle.externalBin).toEqual([`binaries/${HOST_CRATE}`]);
    expect(config.bundle.resources).toEqual({
      "../../extension/dist/": "extension/",
      "windows/com.obskure.host.json": "com.obskure.host.json",
    });
  });

  test("Tauri builds go through prepare.mjs, run from app/ wherever the CLI starts", () => {
    // A relative hook cwd is resolved from app/src-tauri; without one Tauri
    // uses the nearest package.json from where the CLI runs.
    expect(config.build.beforeBuildCommand).toEqual({ script: "bun ../scripts/prepare.mjs --release", cwd: ".." });
    expect(config.build.beforeDevCommand).toEqual({ script: "bun ../scripts/prepare.mjs --no-ui && bun run dev", cwd: ".." });
    expect(config.build.frontendDist).toBe("../dist");
  });
});
