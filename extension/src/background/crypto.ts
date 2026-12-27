/**
 * The extension side of the handshake and session in docs/PROTOCOL.md, on
 * WebCrypto only. Private keys and session keys are non-extractable.
 */
import { concat, utf8 } from "../shared/bytes";

const subtle = () => globalThis.crypto.subtle;

export async function sha256(...parts: Uint8Array[]): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await subtle().digest("SHA-256", concat(...parts)));
}

export async function hkdf(ikm: Uint8Array, salt: Uint8Array, info: string, length = 32): Promise<Uint8Array<ArrayBuffer>> {
  const key = await subtle().importKey("raw", concat(ikm), "HKDF", false, ["deriveBits"]);
  const bits = await subtle().deriveBits({ name: "HKDF", hash: "SHA-256", salt: concat(salt), info: utf8(info) }, key, length * 8);
  return new Uint8Array(bits);
}

async function hmacKey(k: Uint8Array, usage: "sign" | "verify"): Promise<CryptoKey> {
  return subtle().importKey("raw", concat(k), { name: "HMAC", hash: "SHA-256" }, false, [usage]);
}

export async function hmac(k: Uint8Array, ...parts: Uint8Array[]): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await subtle().sign("HMAC", await hmacKey(k, "sign"), concat(...parts)));
}

/** Constant time, by WebCrypto. */
export async function hmacVerify(k: Uint8Array, mac: Uint8Array, ...parts: Uint8Array[]): Promise<boolean> {
  return subtle().verify("HMAC", await hmacKey(k, "verify"), concat(mac), concat(...parts));
}

export interface EcdhPair {
  privateKey: CryptoKey;
  /** Uncompressed point, 65 bytes. */
  publicRaw: Uint8Array<ArrayBuffer>;
}

export async function ecdhPair(): Promise<EcdhPair> {
  const pair = await subtle().generateKey({ name: "ECDH", namedCurve: "P-256" }, false, ["deriveBits"]);
  const publicRaw = new Uint8Array(await subtle().exportKey("raw", pair.publicKey));
  return { privateKey: pair.privateKey, publicRaw };
}

export function isP256Point(raw: Uint8Array): boolean {
  return raw.length === 65 && raw[0] === 0x04;
}

/** The x coordinate of the shared point, 32 bytes. Throws if `peer` is not on the curve. */
export async function ecdh(privateKey: CryptoKey, peer: Uint8Array): Promise<Uint8Array<ArrayBuffer>> {
  if (!isP256Point(peer)) throw new Error("bad public key");
  const pub = await subtle().importKey("raw", concat(peer), { name: "ECDH", namedCurve: "P-256" }, false, []);
  return new Uint8Array(await subtle().deriveBits({ name: "ECDH", public: pub }, privateKey, 256));
}

export const pairCommit = (pubE: Uint8Array, nonceE: Uint8Array) => sha256(pubE, nonceE);

export const pairTranscript = (pubE: Uint8Array, nonceE: Uint8Array, pubA: Uint8Array, nonceA: Uint8Array) =>
  sha256(utf8("obskure pair v1"), pubE, nonceE, pubA, nonceA);

export const pairKey = (shared: Uint8Array, transcript: Uint8Array) => hkdf(shared, transcript, "obskure/v1/pair");

/** `u32be(T[0..4]) mod 1000000`, shown as "123 456". */
export function pairCode(transcript: Uint8Array): string {
  if (transcript.length < 4) throw new Error("short transcript");
  const n = new DataView(transcript.buffer, transcript.byteOffset, 4).getUint32(0, false) % 1_000_000;
  const s = String(n).padStart(6, "0");
  return `${s.slice(0, 3)} ${s.slice(3)}`;
}

export const appMac = (k: Uint8Array, nonceE: Uint8Array, nonceA: Uint8Array) => hmac(k, utf8("app"), nonceE, nonceA);
export const extMac = (k: Uint8Array, nonceE: Uint8Array, nonceA: Uint8Array) => hmac(k, utf8("ext"), nonceE, nonceA);
export const verifyAppMac = (k: Uint8Array, mac: Uint8Array, nonceE: Uint8Array, nonceA: Uint8Array) =>
  hmacVerify(k, mac, utf8("app"), nonceE, nonceA);

export interface SessionKeys {
  e2a: CryptoKey;
  a2e: CryptoKey;
}

async function aesKey(raw: Uint8Array, usage: "encrypt" | "decrypt"): Promise<CryptoKey> {
  return subtle().importKey("raw", concat(raw), "AES-GCM", false, [usage]);
}

/** Raw key bytes, for test vectors. */
export async function sessionKeyBytes(k: Uint8Array, nonceE: Uint8Array, nonceA: Uint8Array) {
  const salt = concat(nonceE, nonceA);
  return { e2a: await hkdf(k, salt, "obskure/v1/e2a"), a2e: await hkdf(k, salt, "obskure/v1/a2e") };
}

export async function sessionKeys(k: Uint8Array, nonceE: Uint8Array, nonceA: Uint8Array): Promise<SessionKeys> {
  const raw = await sessionKeyBytes(k, nonceE, nonceA);
  const keys = { e2a: await aesKey(raw.e2a, "encrypt"), a2e: await aesKey(raw.a2e, "decrypt") };
  raw.e2a.fill(0);
  raw.a2e.fill(0);
  return keys;
}

export const MAX_COUNTER = Number.MAX_SAFE_INTEGER;

/** 4 zero bytes, then the counter as u64 big endian. */
export function gcmNonce(counter: number): Uint8Array<ArrayBuffer> {
  if (!Number.isSafeInteger(counter) || counter < 0) throw new Error("bad counter");
  const iv = new Uint8Array(12);
  const view = new DataView(iv.buffer);
  view.setUint32(4, Math.floor(counter / 2 ** 32), false);
  view.setUint32(8, counter >>> 0, false);
  return iv;
}

export async function seal(key: CryptoKey, counter: number, plaintext: Uint8Array): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await subtle().encrypt({ name: "AES-GCM", iv: gcmNonce(counter) }, key, concat(plaintext)));
}

/** Throws on a wrong key, counter or any tampering. */
export async function open(key: CryptoKey, counter: number, ciphertext: Uint8Array): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await subtle().decrypt({ name: "AES-GCM", iv: gcmNonce(counter) }, key, concat(ciphertext)));
}

export async function importSealKey(raw: Uint8Array): Promise<CryptoKey> {
  return aesKey(raw, "encrypt");
}

export async function importOpenKey(raw: Uint8Array): Promise<CryptoKey> {
  return aesKey(raw, "decrypt");
}
