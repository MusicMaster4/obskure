// The app side of docs/PROTOCOL.md on node:crypto, independent of the extension's WebCrypto code.
import { createCipheriv, createDecipheriv, createECDH, createHash, createHmac, hkdfSync, randomBytes, timingSafeEqual } from "node:crypto";
import type { Link, LinkHandlers, Pairing, PairingStore } from "../../src/background/client";

const sha = (...parts: Buffer[]) => createHash("sha256").update(Buffer.concat(parts)).digest();
const hmac = (k: Buffer, ...parts: Buffer[]) => createHmac("sha256", k).update(Buffer.concat(parts)).digest();
const hkdf = (ikm: Buffer, salt: Buffer, info: string) => Buffer.from(hkdfSync("sha256", ikm, salt, info, 32));
const b64 = (x: Buffer) => x.toString("base64");
const unb64 = (s: unknown) => Buffer.from(String(s), "base64");
const iv = (n: number) => {
  const out = Buffer.alloc(12);
  out.writeBigUInt64BE(BigInt(n), 4);
  return out;
};

export type Reply = (req: Record<string, unknown>) => Record<string, unknown>;

export interface FakeAppOptions {
  locked?: boolean;
  pairings?: Map<string, Buffer>;
  /** Answer to a pairing request, or "wait" to leave it hanging. */
  allow?: "allow" | "deny" | "wait";
  replies?: Record<string, Reply>;
  disk?: string;
}

/** One app process. Every `connect()` is one native messaging connection. */
export class FakeApp {
  locked: boolean;
  pairings: Map<string, Buffer>;
  allow: "allow" | "deny" | "wait";
  replies: Record<string, Reply>;
  disk: string;
  /** Every frame the extension sent, per connection. */
  seen: Array<Record<string, unknown>>[] = [];
  links: FakeLink[] = [];
  lastCode: string | null = null;

  constructor(o: FakeAppOptions = {}) {
    this.locked = o.locked ?? false;
    this.pairings = o.pairings ?? new Map();
    this.allow = o.allow ?? "allow";
    this.replies = o.replies ?? {};
    this.disk = o.disk ?? "0.1.0";
  }

  transport = (h: LinkHandlers): Link => {
    const link = new FakeLink(this, h);
    this.links.push(link);
    this.seen.push(link.seen);
    return link;
  };

  get link(): FakeLink {
    return this.links[this.links.length - 1]!;
  }

  unlock(): void {
    this.locked = false;
    for (const l of this.links) if (!l.closed && l.toldLocked) l.send({ t: "ready" });
  }

  lock(): void {
    this.locked = true;
    for (const l of this.links) l.vaultLocked();
  }
}

export class FakeLink implements Link {
  seen: Array<Record<string, unknown>> = [];
  closed = false;
  toldLocked = false;
  private nonceE: Buffer | null = null;
  private pair: { ecdh: ReturnType<typeof createECDH>; nonceA: Buffer; commit: Buffer } | null = null;
  private challenge: { id: string; key: Buffer; nonceA: Buffer } | null = null;
  session: { e2a: Buffer; a2e: Buffer; send: number; recv: number } | null = null;

  constructor(
    private readonly app: FakeApp,
    private readonly h: LinkHandlers,
  ) {}

  post(frame: Record<string, unknown>): void {
    if (this.closed) throw new Error("post after close");
    const copy = JSON.parse(JSON.stringify(frame)) as Record<string, unknown>;
    this.seen.push(copy);
    queueMicrotask(() => this.onFrame(copy));
  }

  close(): void {
    this.closed = true;
  }

  /** The app or host ends the connection. */
  drop(reason?: string): void {
    if (this.closed) return;
    this.closed = true;
    this.h.closed(reason);
  }

  send(frame: Record<string, unknown>): void {
    if (!this.closed) queueMicrotask(() => !this.closed && this.h.message(frame));
  }

  sealed(inner: Record<string, unknown>, counter?: number): void {
    const s = this.session!;
    const n = counter ?? s.send++;
    const c = createCipheriv("aes-256-gcm", s.a2e, iv(n));
    const d = Buffer.concat([c.update(JSON.stringify(inner)), c.final(), c.getAuthTag()]);
    this.send({ t: "m", d: b64(d) });
  }

  vaultLocked(): void {
    if (this.session) {
      this.sealed({ ev: "locked" });
      this.session = null;
      this.toldLocked = true;
    }
  }

  private fail() {
    this.drop("Native host has exited.");
  }

  private onFrame(f: Record<string, unknown>) {
    if (this.closed) return;
    if (f.t === "open") return;
    if (this.session) {
      if (f.t !== "m") return this.fail();
      return this.onSealed(f);
    }
    if (this.app.locked) {
      this.toldLocked = true;
      return this.send({ t: "locked", app: "0.1.0", ext: this.app.disk });
    }
    switch (f.t) {
      case "hello": {
        this.nonceE = unb64(f.nonce);
        const key = typeof f.id === "string" ? this.app.pairings.get(f.id) : undefined;
        if (!key) return this.send({ t: "unpaired", app: "0.1.0", ext: this.app.disk });
        const nonceA = randomBytes(32);
        this.challenge = { id: f.id as string, key, nonceA };
        return this.send({ t: "challenge", nonce: b64(nonceA), mac: b64(hmac(key, Buffer.from("app"), this.nonceE, nonceA)) });
      }
      case "pair": {
        const ecdh = createECDH("prime256v1");
        ecdh.generateKeys();
        const nonceA = randomBytes(32);
        this.pair = { ecdh, nonceA, commit: unb64(f.commit) };
        return this.send({ t: "pair_key", pub: b64(ecdh.getPublicKey()), nonce: b64(nonceA) });
      }
      case "pair_open": {
        const p = this.pair;
        if (!p) return this.fail();
        const pubE = unb64(f.pub);
        const nonceE = unb64(f.nonce);
        if (!timingSafeEqual(sha(pubE, nonceE), p.commit)) return this.fail();
        const t = sha(Buffer.from("obskure pair v1"), pubE, nonceE, p.ecdh.getPublicKey(), p.nonceA);
        const key = hkdf(p.ecdh.computeSecret(pubE), t, "obskure/v1/pair");
        this.app.lastCode = String(t.readUInt32BE(0) % 1_000_000).padStart(6, "0").replace(/^(\d{3})/, "$1 ");
        if (this.app.allow === "wait") return;
        if (this.app.allow === "deny") {
          this.send({ t: "denied" });
          return queueMicrotask(() => queueMicrotask(() => this.fail()));
        }
        const id = randomBytes(16).toString("hex");
        this.app.pairings.set(id, key);
        return this.send({ t: "paired", id });
      }
      case "proof": {
        const c = this.challenge;
        if (!c || !this.nonceE) return this.fail();
        const want = hmac(c.key, Buffer.from("ext"), this.nonceE, c.nonceA);
        if (!timingSafeEqual(want, unb64(f.mac))) return this.fail();
        const salt = Buffer.concat([this.nonceE, c.nonceA]);
        this.session = { e2a: hkdf(c.key, salt, "obskure/v1/e2a"), a2e: hkdf(c.key, salt, "obskure/v1/a2e"), send: 0, recv: 0 };
        return this.send({ t: "session" });
      }
      default:
        return this.fail();
    }
  }

  private onSealed(f: Record<string, unknown>) {
    const s = this.session!;
    const d = unb64(f.d);
    let req: Record<string, unknown>;
    try {
      const dec = createDecipheriv("aes-256-gcm", s.e2a, iv(s.recv++));
      dec.setAuthTag(d.subarray(d.length - 16));
      req = JSON.parse(Buffer.concat([dec.update(d.subarray(0, d.length - 16)), dec.final()]).toString("utf8"));
    } catch {
      return this.fail();
    }
    const handler = this.app.replies[String(req.op)];
    if (handler === undefined && req.op === "status") return this.sealed({ i: req.i, ok: true, version: "0.1.0", ext: this.app.disk, count: 3, autofill: true });
    if (!handler) return this.sealed({ i: req.i, ok: false, error: "invalid" });
    const out = handler(req);
    if (out.__noReply) return;
    this.sealed({ i: req.i, ...out });
  }
}

export class MemoryStore implements PairingStore {
  value: Pairing | null = null;
  clears = 0;
  async load() {
    return this.value ? { id: this.value.id, key: new Uint8Array(this.value.key) } : null;
  }
  async save(p: Pairing) {
    this.value = { id: p.id, key: new Uint8Array(p.key) };
  }
  async clear() {
    this.clears += 1;
    this.value = null;
  }
}
