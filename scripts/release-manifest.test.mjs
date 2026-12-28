import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

import { parsePublicKey, parseSignature, unwrapTauriSignature, verify } from "./lib/minisign.mjs";
import { buildManifest, cleanNotes, describeInstaller, idsPublicKey, parseArgs, writeRelease } from "./release-manifest.mjs";

const ROOT = path.resolve(import.meta.dir, "..");
const TAURI = path.join(ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js");
const PASSWORD = "throwaway only";
let dir;
let secretKey;
let publicKey;
let otherPublicKey;

/** A fresh key pair that never leaves the temp folder. */
function generateKey(name) {
  const file = path.join(dir, name);
  const result = spawnSync(process.execPath, [TAURI, "signer", "generate", "--ci", "-p", PASSWORD, "-w", file], { encoding: "utf8" });
  if (result.status !== 0) throw new Error(result.stderr);
  const pub = Buffer.from(readFileSync(`${file}.pub`, "utf8"), "base64").toString("utf8").split("\n")[1].trim();
  return { secret: readFileSync(file, "utf8").trim(), pub };
}

beforeAll(() => {
  dir = mkdtempSync(path.join(tmpdir(), "obskure-sign-"));
  const main = generateKey("release.key");
  secretKey = main.secret;
  publicKey = main.pub;
  otherPublicKey = generateKey("other.key").pub;
}, 60_000);

afterAll(() => rmSync(dir, { recursive: true, force: true }));

function fakeInstaller(name = "Obskure_1.2.3_x64-setup.exe", bytes = "MZ fake installer bytes") {
  const file = path.join(dir, name);
  writeFileSync(file, bytes);
  return file;
}

function outDir() {
  return mkdtempSync(path.join(dir, "out-"));
}

const signingEnv = () => ({ ...process.env, TAURI_SIGNING_PRIVATE_KEY: secretKey, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: PASSWORD });

describe("release.json", () => {
  test("binds the signed APK hash and file name to its channel", () => {
    const apk = path.join(dir, "obskure-testing.apk");
    writeFileSync(apk, "synthetic");
    const args = { version: "1.2.3-testing.4", installer: fakeInstaller(), apk, out: outDir() };
    const { manifest } = writeRelease(args);
    expect(manifest.android).toEqual({ name: "obskure-testing.apk", size: 9,
      sha256: createHash("sha256").update("synthetic").digest("hex") });
    expect(() => writeRelease({ ...args, version: "1.2.3" })).toThrow("Wrong APK");
  });

  test("has exactly the documented fields, in order", () => {
    const manifest = buildManifest({
      version: "1.2.3-testing.4",
      notes: "- one\r\n- two\n",
      date: "2026-12-27T10:11:12.345Z",
      installer: { name: "Obskure_1.2.3-testing.4_x64-setup.exe", size: 10, sha256: "ab".repeat(32) },
    });
    expect(Object.keys(manifest)).toEqual(["version", "channel", "tag", "notes", "pub_date", "installer"]);
    expect(Object.keys(manifest.installer)).toEqual(["name", "size", "sha256"]);
    expect(manifest).toMatchObject({ version: "1.2.3-testing.4", channel: "testing", tag: "v1.2.3-testing.4", notes: "- one\n- two", pub_date: "2026-12-27T10:11:12Z" });
  });

  test("the channel always comes from the version", () => {
    const installer = { name: "a.exe", size: 1, sha256: "00".repeat(32) };
    expect(buildManifest({ version: "1.0.0", notes: "", date: 0, installer }).channel).toBe("stable");
    expect(() => buildManifest({ version: "1.0", notes: "", date: 0, installer })).toThrow();
  });

  test("the installer is described by name, size and SHA-256", () => {
    const file = fakeInstaller();
    expect(describeInstaller(file)).toEqual({
      name: "Obskure_1.2.3_x64-setup.exe",
      size: 23,
      sha256: createHash("sha256").update("MZ fake installer bytes").digest("hex"),
    });
  });

  test("odd installer names and empty files are refused", () => {
    expect(() => describeInstaller(fakeInstaller("setup.msi"))).toThrow();
    expect(() => describeInstaller(fakeInstaller("a b.exe"))).toThrow();
    expect(() => describeInstaller(fakeInstaller("a+b.exe"))).toThrow();
    expect(() => describeInstaller(fakeInstaller(".hidden.exe"))).toThrow();
    expect(() => describeInstaller(fakeInstaller(`${"a".repeat(252)}.exe`))).toThrow();
    expect(describeInstaller(fakeInstaller(`${"a".repeat(251)}.exe`)).name).toHaveLength(255);
    expect(() => describeInstaller(fakeInstaller("empty.exe", ""))).toThrow();
  });

  test("long notes are cut", () => {
    expect(cleanNotes("x".repeat(5000))).toHaveLength(4000);
    expect(cleanNotes(undefined)).toBe("");
  });

  test("arguments", () => {
    expect(parseArgs(["--version", "1.0.0", "--installer", "a.exe", "--out", ".", "--sign"])).toMatchObject({ version: "1.0.0", sign: true });
    expect(() => parseArgs(["--version", "1.0.0", "--installer", "a.exe"])).toThrow();
    expect(() => parseArgs(["--version", "v1.0.0", "--installer", "a.exe", "--out", "."])).toThrow();
    expect(() => parseArgs(["--version", "1.0.0", "--installer", "a.exe", "--out", ".", "--date", "soon"])).toThrow();
    expect(() => parseArgs(["--version", "1.0.0", "--installer", "a.exe", "--out", ".", "--key", "x"])).toThrow();
  });
});

describe("the update key", () => {
  const ids = readFileSync(path.join(ROOT, "docs", "IDS.md"), "utf8");

  test("is read from docs/IDS.md and is a valid minisign Ed25519 key", () => {
    const key = idsPublicKey(ids);
    expect(key).toBe("RWQGxUSoYzDyENME1Qnabd31my9ILmAg5R4OCerdEa26La+SSYqBfDLl");
    expect(parsePublicKey(key).key).toHaveLength(32);
  });

  test("a missing row is an error", () => {
    expect(() => idsPublicKey("| What | Value |\n")).toThrow();
  });
});

describe("signing round trip with a throwaway key", () => {
  test("release.json.sig is the plain minisign text and verifies", () => {
    const out = outDir();
    const notes = path.join(out, "notes.md");
    writeFileSync(notes, "- Faster unlock");
    const result = writeRelease(
      { version: "1.2.3", installer: fakeInstaller(), out, notesFile: notes, sign: true, publicKey },
      { env: signingEnv() },
    );
    const body = readFileSync(path.join(out, "release.json"));
    const sig = readFileSync(path.join(out, "release.json.sig"), "utf8");
    expect(JSON.parse(body).notes).toBe("- Faster unlock");
    // Four lines in the order minisign-verify's Signature::decode reads them.
    const lines = sig.trimEnd().split("\n");
    expect(lines).toHaveLength(4);
    expect(lines[0]).toStartWith("untrusted comment: ");
    expect(lines[2]).toStartWith("trusted comment: ");
    expect(parseSignature(sig).algorithm).toBe("ED");
    expect(verify(body, sig, publicKey).trustedComment).toContain("1.2.3");
    expect(result.trustedComment).toContain("release.json");
  }, 30_000);

  test("a tampered manifest does not verify", () => {
    const out = outDir();
    writeRelease({ version: "1.2.4", installer: fakeInstaller(), out, sign: true, publicKey }, { env: signingEnv() });
    const sig = readFileSync(path.join(out, "release.json.sig"), "utf8");
    const forged = readFileSync(path.join(out, "release.json"), "utf8").replace("1.2.4", "9.9.9");
    expect(() => verify(Buffer.from(forged), sig, publicKey)).toThrow(/does not match/);
  }, 30_000);

  test("a forged trusted comment does not verify", () => {
    const out = outDir();
    writeRelease({ version: "1.2.5", installer: fakeInstaller(), out, sign: true, publicKey }, { env: signingEnv() });
    const body = readFileSync(path.join(out, "release.json"));
    const sig = readFileSync(path.join(out, "release.json.sig"), "utf8").replace(/^trusted comment: .*$/m, "trusted comment: timestamp:1\tfile:release.json");
    expect(() => verify(body, sig, publicKey)).toThrow(/trusted comment/);
  }, 30_000);

  test("signing with a key the app does not trust fails and leaves no signature", () => {
    const out = outDir();
    expect(() =>
      writeRelease({ version: "1.2.6", installer: fakeInstaller(), out, sign: true, publicKey: otherPublicKey }, { env: signingEnv() }),
    ).toThrow(/different key/);
    expect(existsSync(path.join(out, "release.json.sig"))).toBe(false);
  }, 30_000);

  test("the real public key refuses a throwaway signature", () => {
    const out = outDir();
    expect(() => writeRelease({ version: "1.2.7", installer: fakeInstaller(), out, sign: true }, { env: signingEnv() })).toThrow();
    expect(existsSync(path.join(out, "release.json.sig"))).toBe(false);
  }, 30_000);

  test("a wrong password or a missing key fails", () => {
    const out = outDir();
    expect(() =>
      writeRelease(
        { version: "1.2.8", installer: fakeInstaller(), out, sign: true, publicKey },
        { env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: secretKey, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "wrong" } },
      ),
    ).toThrow(/tauri signer sign failed/);
    const env = { ...process.env };
    delete env.TAURI_SIGNING_PRIVATE_KEY;
    expect(() => writeRelease({ version: "1.2.8", installer: fakeInstaller(), out, sign: true, publicKey }, { env })).toThrow(/not set/);
    expect(existsSync(path.join(out, "release.json.sig"))).toBe(false);
  }, 30_000);
});

describe("minisign parsing", () => {
  test("legacy signatures are refused like minisign-verify does without allow_legacy", () => {
    const out = outDir();
    writeRelease({ version: "1.3.0", installer: fakeInstaller(), out, sign: true, publicKey }, { env: signingEnv() });
    const body = readFileSync(path.join(out, "release.json"));
    const lines = readFileSync(path.join(out, "release.json.sig"), "utf8").split("\n");
    const bin = Buffer.from(lines[1], "base64");
    bin.write("Ed", 0, "latin1");
    lines[1] = bin.toString("base64");
    expect(() => verify(body, lines.join("\n"), publicKey)).toThrow(/legacy/);
  }, 30_000);

  test("malformed text is refused", () => {
    expect(() => parseSignature("just one line")).toThrow();
    expect(() => parseSignature("untrusted comment: x\n!!!\ntrusted comment: y\nAAAA")).toThrow();
    expect(() => parsePublicKey("RWQ")).toThrow();
    expect(() => unwrapTauriSignature("bm90IGEgc2lnbmF0dXJl")).toThrow();
  });
});
