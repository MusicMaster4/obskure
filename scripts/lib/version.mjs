/**
 * Version arithmetic for the two release channels.
 *
 * Stable builds (branch `main`) carry `X.Y.Z`. Beta builds (branch `testing`)
 * carry `X.Y.Z-testing.N`: `X.Y.Z` is the stable release the betas lead to and
 * `N` counts the betas published for it.
 *
 * Numbers roll like an odometer: patch fills 0..99 and carries into minor,
 * minor fills 0..99 and carries into major, major is unbounded.
 */

export const BETA = "testing";
/** Published by the first push to `main`. */
export const FIRST_STABLE = "1.0.0";
export const PATCH_MAX = 99;
export const MINOR_MAX = 99;

const PATTERN = new RegExp(`^v?(0|[1-9]\\d*)\\.(0|[1-9]\\d*)\\.(0|[1-9]\\d*)(?:-${BETA}\\.([1-9]\\d*))?$`);

/** `1.2.3`, `v1.2.3` or `1.2.3-testing.4`, or null for anything else. */
export function parseVersion(input) {
  const match = PATTERN.exec(String(input).trim());
  if (!match) return null;
  const [, major, minor, patch, iteration] = match;
  return {
    major: Number(major),
    minor: Number(minor),
    patch: Number(patch),
    channel: iteration === undefined ? "stable" : "testing",
    iteration: iteration === undefined ? 0 : Number(iteration),
  };
}

export function formatVersion(v) {
  const base = `${v.major}.${v.minor}.${v.patch}`;
  return v.channel === "stable" ? base : `${base}-${BETA}.${v.iteration}`;
}

/** The channel a version belongs to, or null when it is not one of ours. */
export function channelOf(version) {
  return parseVersion(version)?.channel ?? null;
}

export function baseOf(v) {
  return { major: v.major, minor: v.minor, patch: v.patch, channel: "stable", iteration: 0 };
}

/** Next stable version above `v`. A beta suffix is ignored. */
export function bump(v, level = "patch") {
  let { major, minor, patch } = v;
  if (level === "major") {
    major += 1;
    minor = 0;
    patch = 0;
  } else if (level === "minor") {
    minor += 1;
    patch = 0;
  } else if (level === "patch") {
    patch += 1;
  } else {
    throw new Error(`unknown bump level: ${level}`);
  }
  if (patch > PATCH_MAX) {
    patch = 0;
    minor += 1;
  }
  if (minor > MINOR_MAX) {
    minor = 0;
    major += 1;
  }
  return { major, minor, patch, channel: "stable", iteration: 0 };
}

/** Semver order: `1.0.3-testing.9` sorts before `1.0.3`. */
export function compareVersions(a, b) {
  if (a.major !== b.major) return a.major - b.major;
  if (a.minor !== b.minor) return a.minor - b.minor;
  if (a.patch !== b.patch) return a.patch - b.patch;
  if (a.channel !== b.channel) return a.channel === "stable" ? 1 : -1;
  return a.iteration - b.iteration;
}

/**
 * True when `candidate` should be offered to a build running `current`. The
 * channels never mix, and only a strictly newer version counts, so an old
 * signed release cannot be replayed.
 */
export function isUpdateFor(current, candidate) {
  const a = parseVersion(current);
  const b = parseVersion(candidate);
  if (!a || !b || a.channel !== b.channel) return false;
  return compareVersions(b, a) > 0;
}

function parseTags(tags) {
  return tags.map(parseVersion).filter(Boolean);
}

function highest(versions) {
  return versions.reduce((best, v) => (best === null || compareVersions(v, best) > 0 ? v : best), null);
}

export function latestStable(tags) {
  return highest(parseTags(tags).filter((v) => v.channel === "stable"));
}

/** The highest base of a beta that no stable release has reached yet, or null. */
export function pendingBetaBase(tags, stable) {
  const ahead = parseTags(tags)
    .filter((v) => v.channel === "testing")
    .map(baseOf)
    .filter((b) => stable === null || compareVersions(b, stable) > 0);
  return highest(ahead);
}

/** Highest beta counter published for `base`, 0 when there is none. */
export function latestIteration(tags, base) {
  return parseTags(tags)
    .filter((v) => v.channel === "testing" && v.major === base.major && v.minor === base.minor && v.patch === base.patch)
    .reduce((max, v) => Math.max(max, v.iteration), 0);
}

/**
 * The version the next release of `channel` carries.
 *
 * Both channels count from the newest stable tag, so a beta always leads to
 * the next stable. A package.json version above that tag wins, which is how
 * to jump to an exact number. Before any stable tag, main publishes 1.0.0 and
 * testing counts toward it. A beta never drops below a beta not yet released
 * as stable.
 */
export function resolveVersion({ channel, tags, packageVersion, level = "patch" }) {
  if (channel !== "stable" && channel !== "testing") throw new Error(`unknown channel: ${channel}`);
  const parsed = parseVersion(packageVersion);
  if (!parsed) throw new Error(`package.json version is not X.Y.Z: ${packageVersion}`);
  const pkg = baseOf(parsed);
  const stable = latestStable(tags);
  const first = baseOf(parseVersion(FIRST_STABLE));

  let base;
  if (stable === null) base = compareVersions(pkg, first) > 0 ? pkg : first;
  else if (compareVersions(pkg, stable) > 0) base = pkg;
  else base = bump(stable, level);

  if (channel === "stable") return formatVersion(base);
  // Betas never go back. Beta installs only take a newer version, so after a
  // manual minor or major bump on testing, later betas keep that base.
  const pending = pendingBetaBase(tags, stable);
  if (pending !== null && compareVersions(pending, base) > 0) base = pending;
  return formatVersion({ ...base, channel: "testing", iteration: latestIteration(tags, base) + 1 });
}

/** Only these two branches ever publish. */
export function channelForBranch(branch) {
  const name = String(branch).replace(/^refs\/heads\//, "");
  if (name === "main") return "stable";
  if (name === BETA) return "testing";
  return null;
}

/**
 * Chrome wants one to four dot separated integers up to 65535. Betas add the
 * counter as a fourth part; `version_name` keeps the readable form.
 */
export function extensionVersion(version) {
  const v = parseVersion(version);
  if (!v) throw new Error(`not a release version: ${version}`);
  const parts = [v.major, v.minor, v.patch];
  if (v.channel === "testing") parts.push(v.iteration);
  if (parts.some((p) => p > 65535)) throw new Error(`version part above 65535: ${version}`);
  return parts.join(".");
}
