import { describe, expect, test } from "bun:test";

import {
  bump,
  channelForBranch,
  channelOf,
  compareVersions,
  extensionVersion,
  formatVersion,
  isUpdateFor,
  latestIteration,
  latestStable,
  parseVersion,
  resolveVersion,
} from "./version.mjs";

const v = (s) => parseVersion(s);

describe("parsing", () => {
  test("stable, beta and a leading v", () => {
    expect(v("1.2.3")).toEqual({ major: 1, minor: 2, patch: 3, channel: "stable", iteration: 0 });
    expect(v("v1.2.3-testing.4")).toEqual({ major: 1, minor: 2, patch: 3, channel: "testing", iteration: 4 });
  });

  test("anything else is refused", () => {
    for (const bad of ["1.2", "1.2.3.4", "1.2.3-beta.1", "1.2.3-testing", "1.2.3-testing.0", "01.2.3", "channel-testing", "", "1.2.3 x"]) {
      expect(v(bad)).toBeNull();
    }
  });

  test("format is the inverse of parse", () => {
    for (const s of ["0.1.0", "1.0.0", "12.99.99", "1.0.4-testing.2"]) expect(formatVersion(v(s))).toBe(s);
  });

  test("channel follows the suffix", () => {
    expect(channelOf("1.0.0")).toBe("stable");
    expect(channelOf("1.0.0-testing.3")).toBe("testing");
    expect(channelOf("nonsense")).toBeNull();
  });
});

describe("odometer", () => {
  test("patch, minor and major", () => {
    expect(formatVersion(bump(v("1.0.3")))).toBe("1.0.4");
    expect(formatVersion(bump(v("1.0.3"), "minor"))).toBe("1.1.0");
    expect(formatVersion(bump(v("1.4.3"), "major"))).toBe("2.0.0");
  });

  test("patch carries into minor, minor into major", () => {
    expect(formatVersion(bump(v("1.0.99")))).toBe("1.1.0");
    expect(formatVersion(bump(v("1.99.99")))).toBe("2.0.0");
    expect(formatVersion(bump(v("1.99.5"), "minor"))).toBe("2.0.0");
  });

  test("a beta suffix is dropped by a bump", () => {
    expect(formatVersion(bump(v("1.0.3-testing.7")))).toBe("1.0.4");
  });

  test("an unknown level is an error", () => {
    expect(() => bump(v("1.0.0"), "huge")).toThrow();
  });
});

describe("ordering and updates", () => {
  test("a beta sorts before its stable release", () => {
    expect(compareVersions(v("1.0.3-testing.9"), v("1.0.3"))).toBeLessThan(0);
    expect(compareVersions(v("1.0.3-testing.2"), v("1.0.3-testing.10"))).toBeLessThan(0);
    expect(compareVersions(v("1.0.10"), v("1.0.9"))).toBeGreaterThan(0);
  });

  test("only a strictly newer version of the same channel is an update", () => {
    expect(isUpdateFor("1.0.3", "1.0.4")).toBe(true);
    expect(isUpdateFor("1.0.4-testing.1", "1.0.4-testing.2")).toBe(true);
    expect(isUpdateFor("1.0.4", "1.0.4")).toBe(false);
    expect(isUpdateFor("1.0.4", "1.0.3")).toBe(false);
  });

  test("the channels never cross", () => {
    expect(isUpdateFor("1.0.3", "1.0.4-testing.1")).toBe(false);
    expect(isUpdateFor("1.0.4-testing.5", "1.0.4")).toBe(false);
    expect(isUpdateFor("1.0.4-testing.5", "9.0.0")).toBe(false);
  });

  test("garbage is never an update", () => {
    expect(isUpdateFor("1.0.0", "2.0")).toBe(false);
    expect(isUpdateFor("dev", "1.0.0")).toBe(false);
  });
});

describe("resolving the next release", () => {
  const resolve = (channel, tags, packageVersion = "0.1.0", level) => resolveVersion({ channel, tags, packageVersion, level });

  test("the first push to main publishes 1.0.0, whatever betas came before", () => {
    expect(resolve("stable", [])).toBe("1.0.0");
    expect(resolve("stable", ["v1.0.0-testing.1", "v1.0.0-testing.2", "channel-testing"])).toBe("1.0.0");
  });

  test("betas before the first stable lead to 1.0.0", () => {
    expect(resolve("testing", [])).toBe("1.0.0-testing.1");
    expect(resolve("testing", ["v1.0.0-testing.1", "v1.0.0-testing.2"])).toBe("1.0.0-testing.3");
  });

  test("after a stable release the betas lead to the next patch", () => {
    const tags = ["v1.0.0", "v1.0.1", "v1.0.2", "v1.0.3", "channel-testing"];
    expect(resolve("testing", tags)).toBe("1.0.4-testing.1");
    expect(resolve("testing", [...tags, "v1.0.4-testing.1"])).toBe("1.0.4-testing.2");
    expect(resolve("stable", [...tags, "v1.0.4-testing.1"])).toBe("1.0.4");
  });

  test("a stable release restarts the beta counter", () => {
    expect(resolve("testing", ["v1.0.3", "v1.0.4-testing.1", "v1.0.4-testing.2", "v1.0.4"])).toBe("1.0.5-testing.1");
  });

  test("a manual minor or major bump", () => {
    expect(resolve("stable", ["v1.0.3"], "0.1.0", "minor")).toBe("1.1.0");
    expect(resolve("testing", ["v1.0.3"], "0.1.0", "major")).toBe("2.0.0-testing.1");
  });

  test("after a manual bump on testing, later betas never go back", () => {
    const tags = ["v1.0.3", "v1.1.0-testing.1"];
    expect(resolve("testing", tags)).toBe("1.1.0-testing.2");
    expect(resolve("testing", [...tags, "v1.0.4"])).toBe("1.1.0-testing.2");
    expect(resolve("testing", [...tags, "v1.0.4", "v1.1.0"])).toBe("1.1.1-testing.1");
    expect(resolve("testing", [...tags, "v2.0.0-testing.1"], "0.1.0", "minor")).toBe("2.0.0-testing.2");
  });

  test("stable ignores pending betas and counts from the newest stable tag", () => {
    expect(resolve("stable", ["v1.0.3", "v1.1.0-testing.1"])).toBe("1.0.4");
    expect(resolve("stable", ["v1.0.3", "v1.1.0-testing.1"], "0.1.0", "minor")).toBe("1.1.0");
  });

  test("a package.json above the newest stable tag wins", () => {
    expect(resolve("stable", ["v1.0.3"], "2.5.0")).toBe("2.5.0");
    expect(resolve("testing", ["v1.0.3"], "2.5.0")).toBe("2.5.0-testing.1");
    expect(resolve("stable", [], "3.0.0")).toBe("3.0.0");
    expect(resolve("stable", ["v1.0.3"], "1.0.3")).toBe("1.0.4");
  });

  test("tags that are not ours are ignored", () => {
    expect(latestStable(["release-7", "v2", "channel-testing", "v1.2.3", "v1.10.0"])).toEqual(v("1.10.0"));
    expect(latestIteration(["v1.0.4-testing.3", "v1.0.5-testing.9", "v1.0.4-testing.x"], v("1.0.4"))).toBe(3);
  });

  test("a bad package.json version or channel is an error", () => {
    expect(() => resolve("stable", [], "latest")).toThrow();
    expect(() => resolve("nightly", [])).toThrow();
  });
});

describe("branches", () => {
  test("only main and testing publish", () => {
    expect(channelForBranch("main")).toBe("stable");
    expect(channelForBranch("refs/heads/testing")).toBe("testing");
    for (const b of ["master", "dev", "testing-2", "feature/main", "refs/heads/feature"]) expect(channelForBranch(b)).toBeNull();
  });
});

describe("extension version", () => {
  test("Chrome gets integers, betas add the counter", () => {
    expect(extensionVersion("1.2.3")).toBe("1.2.3");
    expect(extensionVersion("1.2.3-testing.4")).toBe("1.2.3.4");
  });

  test("parts above 65535 or a bad version are refused", () => {
    expect(() => extensionVersion("70000.0.0")).toThrow();
    expect(() => extensionVersion("1.0.0-testing.70000")).toThrow();
    expect(() => extensionVersion("1.0")).toThrow();
  });
});
