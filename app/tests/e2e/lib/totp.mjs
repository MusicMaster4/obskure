// The vault authenticator's codes, as a phone app would show them: SHA-1, 6 digits,
// 30 seconds. The app takes a code within one step of now, and only for a step newer
// than the last one it took, so `nextCode` hands out the oldest unused step it can.
import { createHmac } from "node:crypto";

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const PERIOD_MS = 30_000;

export function base32(text) {
  let bits = 0;
  let value = 0;
  const out = [];
  for (const ch of text.toUpperCase().replace(/[\s=-]/g, "")) {
    const index = ALPHABET.indexOf(ch);
    if (index < 0) throw new Error(`not base32: ${ch}`);
    value = (value << 5) | index;
    bits += 5;
    if (bits >= 8) {
      out.push((value >>> (bits - 8)) & 0xff);
      bits -= 8;
    }
  }
  return Buffer.from(out);
}

export function codeAt(secret, step) {
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(step));
  const mac = createHmac("sha1", base32(secret)).update(counter).digest();
  const offset = mac[mac.length - 1] & 0x0f;
  const number = (mac.readUInt32BE(offset) & 0x7fffffff) % 1_000_000;
  return String(number).padStart(6, "0");
}

const used = new Map();

/// A code for a step this secret has not used yet. Waits for the next step if needed.
export async function nextCode(secret) {
  for (;;) {
    const now = Date.now();
    const step = Math.floor(now / PERIOD_MS);
    // The step before is only safe while this one has a while to run.
    const fresh = now % PERIOD_MS < PERIOD_MS - 5_000 ? step - 1 : step;
    const pick = Math.max(fresh, (used.get(secret) ?? -1) + 1);
    if (pick <= step + 1) {
      used.set(secret, pick);
      return codeAt(secret, pick);
    }
    await new Promise((r) => setTimeout(r, (step + 1) * PERIOD_MS - now + 50));
  }
}

/// A code that is wrong now and in the steps around it.
export function wrongCode(secret) {
  const step = Math.floor(Date.now() / PERIOD_MS);
  const near = new Set([-1, 0, 1].map((d) => codeAt(secret, step + d)));
  for (let n = 0; ; n += 1) {
    const code = String(n).padStart(6, "0");
    if (!near.has(code)) return code;
  }
}
