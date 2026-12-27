/**
 * Works out the version the next release carries, from the tags already in
 * the repository.
 *
 *   bun scripts/release-version.mjs --branch testing [--bump patch|minor|major]
 *   bun scripts/release-version.mjs --channel stable --dry-run
 *
 * Prints `version=`, `tag=` and `channel=` lines and appends them to
 * $GITHUB_OUTPUT inside Actions (not with --dry-run).
 */
import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { channelForBranch, resolveVersion } from "./lib/version.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export function parseArgs(argv) {
  const args = { channel: "stable", bump: "patch", dryRun: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--channel" || arg === "--bump" || arg === "--branch") {
      const value = argv[++i];
      if (value === undefined) throw new Error(`${arg} needs a value`);
      args[arg.slice(2)] = value;
    } else if (arg === "--dry-run") args.dryRun = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  // A workflow input that was not set arrives as an empty string.
  if (!args.bump) args.bump = "patch";
  if (args.branch !== undefined) {
    const channel = channelForBranch(args.branch);
    if (!channel) throw new Error(`branch ${args.branch} does not publish releases (only main and testing do)`);
    args.channel = channel;
  }
  if (!["stable", "testing"].includes(args.channel)) throw new Error(`--channel must be stable or testing, got: ${args.channel}`);
  if (!["patch", "minor", "major"].includes(args.bump)) throw new Error(`--bump must be patch, minor or major, got: ${args.bump}`);
  return args;
}

export function outputLines({ version, channel }) {
  return [`version=${version}`, `tag=v${version}`, `channel=${channel}`];
}

function gitTags(cwd) {
  return execFileSync("git", ["tag", "--list"], { cwd, encoding: "utf8" })
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

export function main(argv = process.argv.slice(2), { root = ROOT, tags } = {}) {
  const args = parseArgs(argv);
  const packageVersion = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version;
  const version = resolveVersion({
    channel: args.channel,
    tags: tags ?? gitTags(root),
    packageVersion,
    level: args.bump,
  });
  const lines = outputLines({ version, channel: args.channel });
  console.log(lines.join("\n"));
  if (process.env.GITHUB_OUTPUT && !args.dryRun) appendFileSync(process.env.GITHUB_OUTPUT, `${lines.join("\n")}\n`);
  return { version, channel: args.channel };
}

if (import.meta.main) {
  try {
    main();
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
