import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { inflateRawSync } from "node:zlib";

import { checkManifest, packExtension, parseArgs } from "../pack-extension.mjs";
import { crc32, zip, zipFolder } from "./zip.mjs";

const dir = mkdtempSync(path.join(tmpdir(), "obskure-zip-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

/** Reads a zip through its central directory, checking every CRC. */
function unzip(buf) {
  const end = buf.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
  const count = buf.readUInt16LE(end + 10);
  let at = buf.readUInt32LE(end + 16);
  const files = {};
  for (let i = 0; i < count; i += 1) {
    expect(buf.readUInt32LE(at)).toBe(0x02014b50);
    const crc = buf.readUInt32LE(at + 16);
    const packedSize = buf.readUInt32LE(at + 20);
    const nameLength = buf.readUInt16LE(at + 28);
    const local = buf.readUInt32LE(at + 42);
    const name = buf.subarray(at + 46, at + 46 + nameLength).toString("utf8");
    expect(buf.readUInt32LE(local)).toBe(0x04034b50);
    const start = local + 30 + buf.readUInt16LE(local + 26) + buf.readUInt16LE(local + 28);
    const data = inflateRawSync(buf.subarray(start, start + packedSize));
    expect(crc32(data)).toBe(crc);
    files[name] = data.toString("utf8");
    at += 46 + nameLength;
  }
  return files;
}

function makeExtension(name) {
  const root = path.join(dir, name);
  mkdirSync(path.join(root, "assets"), { recursive: true });
  writeFileSync(path.join(root, "manifest.json"), JSON.stringify({ manifest_version: 3, version: "1.0.4.2", version_name: "1.0.4-testing.2" }));
  writeFileSync(path.join(root, "assets", "worker.js"), "console.log('w')");
  writeFileSync(path.join(root, "popup.html"), "<!doctype html>");
  return root;
}

describe("zip", () => {
  test("CRC-32 matches the standard check value", () => {
    expect(crc32(Buffer.from("123456789"))).toBe(0xcbf43926);
  });

  test("round trip through the central directory", () => {
    const files = unzip(zipFolder(makeExtension("a")));
    expect(Object.keys(files)).toEqual(["assets/worker.js", "manifest.json", "popup.html"]);
    expect(files["assets/worker.js"]).toBe("console.log('w')");
  });

  test("the same folder gives the same bytes", () => {
    expect(zipFolder(makeExtension("b")).equals(zipFolder(makeExtension("c")))).toBe(true);
  });

  test("unsafe names are refused", () => {
    for (const name of ["../x", "/abs", "a\\b", "", "a/../../b"]) expect(() => zip([{ name, data: "x" }])).toThrow();
  });
});

describe("pack-extension", () => {
  test("packs a built Manifest V3 extension", () => {
    const out = path.join(dir, "out", "obskure-extension.zip");
    expect(packExtension(makeExtension("d"), out).version).toBe("1.0.4-testing.2");
    expect(Object.keys(unzip(readFileSync(out)))).toContain("manifest.json");
  });

  test("--expect-version refuses a stale build", () => {
    const out = path.join(dir, "out", "checked.zip");
    expect(packExtension(makeExtension("e"), out, "1.0.4-testing.2").version).toBe("1.0.4-testing.2");
    expect(() => packExtension(makeExtension("f"), out, "1.0.4-testing.3")).toThrow(/expected 1.0.4-testing.3/);
    expect(() => checkManifest({ manifest_version: 3, version: "1.0.5", version_name: "1.0.4-testing.2" }, "1.0.4-testing.2")).toThrow();
  });

  test("arguments", () => {
    expect(parseArgs(["--expect-version", "1.0.0", "a", "b"])).toEqual({ expected: "1.0.0", dist: path.resolve("a"), out: path.resolve("b") });
    expect(() => parseArgs(["--expect-version"])).toThrow();
    expect(() => parseArgs(["--zip"])).toThrow();
    expect(() => parseArgs(["a", "b", "c"])).toThrow();
  });

  test("refuses a folder that is not a built extension", () => {
    const empty = path.join(dir, "empty");
    mkdirSync(empty);
    expect(() => packExtension(empty, path.join(dir, "x.zip"))).toThrow(/manifest/);
    writeFileSync(path.join(empty, "manifest.json"), JSON.stringify({ manifest_version: 2 }));
    expect(() => packExtension(empty, path.join(dir, "x.zip"))).toThrow(/Manifest V3/);
  });
});
