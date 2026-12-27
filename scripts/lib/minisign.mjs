/**
 * Minisign verification, the same rules as the `minisign-verify` crate the app
 * uses with legacy signatures refused: the signature covers the BLAKE2b-512
 * hash of the file ("ED"), and a second signature covers the first plus the
 * trusted comment.
 */
import crypto from "node:crypto";

const PREHASHED = "ED";
const KEY_ALG = "Ed";

function decodeBase64(text, what) {
  const trimmed = String(text).trim();
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(trimmed)) throw new Error(`${what} is not base64`);
  return Buffer.from(trimmed, "base64");
}

/** The second line of a minisign `.pub` file, as in docs/IDS.md. */
export function parsePublicKey(b64) {
  const bin = decodeBase64(b64, "public key");
  if (bin.length !== 42) throw new Error("public key has the wrong length");
  if (bin.subarray(0, 2).toString("latin1") !== KEY_ALG) throw new Error("public key is not Ed25519");
  return { keyId: bin.subarray(2, 10), key: bin.subarray(10, 42) };
}

/** The four line minisign signature text that `Signature::decode` reads. */
export function parseSignature(text) {
  const lines = String(text).split(/\r?\n/);
  if (lines.length < 4) throw new Error("signature needs four lines");
  const [untrusted, sigLine, trusted, globalLine] = lines;
  if (!untrusted.startsWith("untrusted comment: ")) throw new Error("signature has no untrusted comment");
  if (!trusted.startsWith("trusted comment: ")) throw new Error("signature has no trusted comment");
  const bin = decodeBase64(sigLine, "signature");
  if (bin.length !== 74) throw new Error("signature has the wrong length");
  const global = decodeBase64(globalLine, "global signature");
  if (global.length !== 64) throw new Error("global signature has the wrong length");
  return {
    algorithm: bin.subarray(0, 2).toString("latin1"),
    keyId: bin.subarray(2, 10),
    signature: bin.subarray(10),
    trustedComment: trusted.slice("trusted comment: ".length),
    globalSignature: global,
  };
}

function ed25519Verify(key, message, signature) {
  const publicKey = crypto.createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: key.toString("base64url") }, format: "jwk" });
  return crypto.verify(null, message, publicKey, signature);
}

/** Throws unless `signatureText` is a valid prehashed signature of `data` by `publicKeyB64`. */
export function verify(data, signatureText, publicKeyB64) {
  const pk = parsePublicKey(publicKeyB64);
  const sig = parseSignature(signatureText);
  if (sig.algorithm !== PREHASHED) throw new Error("signature is not prehashed (legacy minisign signatures are refused)");
  if (!sig.keyId.equals(pk.keyId)) throw new Error("signature was made by a different key");
  const digest = crypto.createHash("blake2b512").update(data).digest();
  if (!ed25519Verify(pk.key, digest, sig.signature)) throw new Error("signature does not match the file");
  const global = Buffer.concat([sig.signature, Buffer.from(sig.trustedComment, "utf8")]);
  if (!ed25519Verify(pk.key, global, sig.globalSignature)) throw new Error("trusted comment signature does not match");
  return { trustedComment: sig.trustedComment };
}

/**
 * `tauri signer sign` writes the minisign text base64 encoded once more.
 * The app hands the file straight to `Signature::decode`, so we publish the
 * plain text.
 */
export function unwrapTauriSignature(fileContent) {
  const text = decodeBase64(fileContent, "tauri signature").toString("utf8");
  parseSignature(text);
  return text.endsWith("\n") ? text : `${text}\n`;
}
