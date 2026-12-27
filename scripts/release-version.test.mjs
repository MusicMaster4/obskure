import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

import { formatNotes, previousTag } from "./release-notes.mjs";
import { main, outputLines, parseArgs } from "./release-version.mjs";

const dir = mkdtempSync(path.join(tmpdir(), "obskure-version-"));
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ version: "0.1.0" }));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

describe("release-version arguments", () => {
  test("the branch decides the channel", () => {
    expect(parseArgs(["--branch", "main"]).channel).toBe("stable");
    expect(parseArgs(["--branch", "testing"]).channel).toBe("testing");
  });

  test("any other branch stops the release", () => {
    for (const branch of ["dev", "feature/x", "master", ""]) expect(() => parseArgs(["--branch", branch])).toThrow(/does not publish/);
  });

  test("an empty bump from an unset workflow input means patch", () => {
    expect(parseArgs(["--branch", "main", "--bump", ""]).bump).toBe("patch");
  });

  test("bad values are refused", () => {
    expect(() => parseArgs(["--bump", "huge"])).toThrow();
    expect(() => parseArgs(["--channel", "nightly"])).toThrow();
    expect(() => parseArgs(["--branch"])).toThrow();
    expect(() => parseArgs(["--publish"])).toThrow();
  });
});

describe("release-version output", () => {
  test("lines for $GITHUB_OUTPUT", () => {
    expect(outputLines({ version: "1.0.4-testing.2", channel: "testing" })).toEqual(["version=1.0.4-testing.2", "tag=v1.0.4-testing.2", "channel=testing"]);
  });

  test("writes to $GITHUB_OUTPUT unless it is a dry run", () => {
    const out = path.join(dir, "github-output");
    writeFileSync(out, "");
    const saved = process.env.GITHUB_OUTPUT;
    process.env.GITHUB_OUTPUT = out;
    try {
      expect(main(["--branch", "main"], { root: dir, tags: [] })).toEqual({ version: "1.0.0", channel: "stable" });
      main(["--branch", "testing", "--dry-run"], { root: dir, tags: ["v1.0.0"] });
      expect(readFileSync(out, "utf8")).toBe("version=1.0.0\ntag=v1.0.0\nchannel=stable\n");
    } finally {
      if (saved === undefined) delete process.env.GITHUB_OUTPUT;
      else process.env.GITHUB_OUTPUT = saved;
    }
  });
});

describe("release notes", () => {
  const tags = ["v1.0.0", "v1.0.1-testing.1", "v1.0.1-testing.2", "v1.0.1", "v1.0.2-testing.1", "channel-testing", "1.0.5"];

  test("a stable release counts from the previous stable", () => {
    expect(previousTag(tags, "1.0.2")).toBe("v1.0.1");
    expect(previousTag(tags, "1.0.1")).toBe("v1.0.0");
    expect(previousTag(tags, "1.0.0")).toBeNull();
  });

  test("a beta counts from the previous release of either channel", () => {
    expect(previousTag(tags, "1.0.2-testing.2")).toBe("v1.0.2-testing.1");
    expect(previousTag(tags, "1.0.2-testing.1")).toBe("v1.0.1");
    expect(previousTag(tags, "1.0.1-testing.2")).toBe("v1.0.1-testing.1");
  });

  test("notes are a short list", () => {
    expect(formatNotes(["Fix unlock", "", "Faster search\r"])).toBe("- Fix unlock\n- Faster search");
    expect(formatNotes([])).toBe("Maintenance release.");
    const many = formatNotes(Array.from({ length: 40 }, (_, i) => `change ${i}`)).split("\n");
    expect(many).toHaveLength(31);
    expect(many.at(-1)).toBe("- and 10 more");
  });
});
