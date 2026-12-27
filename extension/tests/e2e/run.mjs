// Runs the end-to-end tests: builds the extension, bundles the React test
// page, registers the fake native host for Chromium only, runs every
// *.e2e.mjs file in parallel, and always removes the registry key.
//   node tests/e2e/run.mjs [name filter]
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { registerHost, unregisterHost } from "./support.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const filter = process.argv[2] ?? "";

function run(cmd, args, env = process.env) {
  const r = spawnSync(cmd, args, { cwd: root, stdio: "inherit", env, shell: false });
  if (r.error) throw r.error;
  return r.status ?? 1;
}

const bun = process.platform === "win32" ? "bun.exe" : "bun";
if (run(bun, ["scripts/build.mjs"]) !== 0) process.exit(1);

const scratch = mkdtempSync(join(tmpdir(), "obskure-e2e-react-"));
const react = join(scratch, "react-app.js");
if (
  run(bun, ["build", "tests/pages/react-app.jsx", "--outfile", react, "--target", "browser", "--format", "iife", "--production"]) !== 0
) {
  process.exit(1);
}

const files = readdirSync(here)
  .filter((f) => f.endsWith(".e2e.mjs") && f.includes(filter))
  .map((f) => join(here, f));

let hostDir = null;
const cleanUp = () => {
  unregisterHost(hostDir);
  rmSync(scratch, { recursive: true, force: true });
};
process.on("SIGINT", () => {
  cleanUp();
  process.exit(130);
});

let status = 1;
try {
  hostDir = registerHost();
  status = run(process.execPath, ["--test", `--test-concurrency=${files.length}`, "--test-timeout=60000", "--test-reporter=spec", ...files], {
    ...process.env,
    OBSKURE_E2E_REACT: react,
  });
} finally {
  cleanUp();
}
process.exit(status);
