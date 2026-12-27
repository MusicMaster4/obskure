// The WebCrypto side checked value by value against the Rust side's vectors.
import { describe, expect, test } from "bun:test";
import vectors from "../../../crates/bridge/tests/vectors.json";
import * as c from "../../src/background/crypto";
import { fromBase64, toBase64, utf8 } from "../../src/shared/bytes";

const b = fromBase64;
const v = vectors;

async function privateKey(jwk: JsonWebKey): Promise<CryptoKey> {
  return crypto.subtle.importKey("jwk", jwk, { name: "ECDH", namedCurve: "P-256" }, false, ["deriveBits"]);
}

describe("pairing", () => {
  test("commitment uses the pairing nonce", async () => {
    expect(toBase64(await c.pairCommit(b(v.ext.pub), b(v.ext.pair_nonce)))).toBe(v.commit);
  });

  test("transcript and code", async () => {
    const t = await c.pairTranscript(b(v.ext.pub), b(v.ext.pair_nonce), b(v.app.pub), b(v.app.pair_nonce));
    expect(toBase64(t)).toBe(v.T);
    expect(c.pairCode(t)).toBe(v.code);
  });

  test("code keeps leading zeros", () => {
    // 0x000003e8 = 1000 -> "001 000"
    expect(c.pairCode(new Uint8Array([0, 0, 3, 0xe8]))).toBe("001 000");
    // 0xffffffff mod 1e6 = 967295
    expect(c.pairCode(new Uint8Array([0xff, 0xff, 0xff, 0xff]))).toBe("967 295");
  });

  test("ECDH agrees both ways and K follows", async () => {
    const fromExt = await c.ecdh(await privateKey(v.ext.jwk as JsonWebKey), b(v.app.pub));
    const fromApp = await c.ecdh(await privateKey(v.app.jwk as JsonWebKey), b(v.ext.pub));
    expect(toBase64(fromExt)).toBe(v.ecdh);
    expect(toBase64(fromApp)).toBe(v.ecdh);
    expect(toBase64(await c.pairKey(fromExt, b(v.T)))).toBe(v.K);
  });

  test("rejects keys that are not uncompressed P-256 points", async () => {
    const priv = await privateKey(v.ext.jwk as JsonWebKey);
    const bad = b(v.app.pub);
    bad[0] = 0x02;
    await expect(c.ecdh(priv, bad)).rejects.toThrow();
    await expect(c.ecdh(priv, b(v.app.pub).subarray(0, 33))).rejects.toThrow();
    const offCurve = b(v.app.pub);
    offCurve[64] = offCurve[64]! ^ 1;
    await expect(c.ecdh(priv, offCurve)).rejects.toThrow();
  });
});

describe("known pairing", () => {
  const K = b(v.K);
  const nE = b(v.ext.hello_nonce);
  const nA = b(v.app.challenge_nonce);

  test("challenge and proof macs", async () => {
    expect(toBase64(await c.appMac(K, nE, nA))).toBe(v.challenge_mac);
    expect(toBase64(await c.extMac(K, nE, nA))).toBe(v.proof_mac);
    expect(await c.verifyAppMac(K, b(v.challenge_mac), nE, nA)).toBe(true);
  });

  test("a wrong mac, key or nonce fails", async () => {
    const mac = b(v.challenge_mac);
    mac[0] = mac[0]! ^ 1;
    expect(await c.verifyAppMac(K, mac, nE, nA)).toBe(false);
    expect(await c.verifyAppMac(K, b(v.proof_mac), nE, nA)).toBe(false);
    expect(await c.verifyAppMac(b(v.ecdh), b(v.challenge_mac), nE, nA)).toBe(false);
    expect(await c.verifyAppMac(K, b(v.challenge_mac), nA, nE)).toBe(false);
  });

  test("session keys", async () => {
    const keys = await c.sessionKeyBytes(K, nE, nA);
    expect(toBase64(keys.e2a)).toBe(v.key_e2a);
    expect(toBase64(keys.a2e)).toBe(v.key_a2e);
  });
});

describe("session messages", () => {
  test("gcm nonce layout", () => {
    expect([...c.gcmNonce(0)]).toEqual(new Array(12).fill(0));
    expect([...c.gcmNonce(1)].slice(8)).toEqual([0, 0, 0, 1]);
    expect([...c.gcmNonce(2 ** 32 + 5)]).toEqual([0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 5]);
    expect(() => c.gcmNonce(-1)).toThrow();
    expect(() => c.gcmNonce(1.5)).toThrow();
  });

  test("seal and open match the vectors", async () => {
    for (const m of v.messages) {
      const raw = b(m.dir === "e2a" ? v.key_e2a : v.key_a2e);
      expect(toBase64(c.gcmNonce(m.counter))).toBe(m.iv);
      const sealed = await c.seal(await c.importSealKey(raw), m.counter, utf8(m.plain));
      expect(toBase64(sealed)).toBe(m.d);
      const opened = await c.open(await c.importOpenKey(raw), m.counter, b(m.d));
      expect(new TextDecoder().decode(opened)).toBe(m.plain);
    }
  });

  test("a wrong counter, key or a flipped bit fails", async () => {
    const m = v.messages[0]!;
    const key = await c.importOpenKey(b(v.key_e2a));
    await expect(c.open(key, 1, b(m.d))).rejects.toThrow();
    await expect(c.open(await c.importOpenKey(b(v.key_a2e)), 0, b(m.d))).rejects.toThrow();
    const flipped = b(m.d);
    flipped[3] = flipped[3]! ^ 0x10;
    await expect(c.open(key, 0, flipped)).rejects.toThrow();
    await expect(c.open(key, 0, b(m.d).subarray(0, 10))).rejects.toThrow();
  });
});
