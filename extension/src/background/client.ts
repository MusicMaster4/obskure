/**
 * The extension end of docs/PROTOCOL.md: hello, pairing, challenge and proof,
 * then the encrypted session. Transport and storage are injected so the whole
 * state machine runs in unit tests against a fake app.
 *
 * Any protocol failure closes the link. Reconnecting is decided by `Reconnect`.
 */
import { equalBytes, fromBase64, randomBytes, toBase64, utf8 } from "../shared/bytes";
import { isId, isObj, isStr, type Obj } from "../shared/check";
import type { ConnState } from "../shared/messages";
import { isReleaseVersion } from "../shared/version";
import * as c from "./crypto";
import { APP_ERRORS, ClientError, parseReply, timeoutFor, type AppError, type Op, type Ops } from "./ops";

export type { ConnState };

export interface ClientStatus {
  state: ConnState;
  /** Pairing code while waiting for Allow in the app, "123 456". */
  code: string | null;
  /** The last pairing request was refused or ran out. */
  denied: boolean;
  /** Fill on page load is on in the app. */
  autofill: boolean;
}

export interface Link {
  post(frame: Obj): void;
  close(): void;
}

export interface LinkHandlers {
  message(frame: unknown): void;
  /** `reason` is the browser's error text, if any. */
  closed(reason: string | undefined): void;
}

export type Transport = (h: LinkHandlers) => Link;

export interface Pairing {
  id: string;
  key: Uint8Array;
}

export interface PairingStore {
  load(): Promise<Pairing | null>;
  save(p: Pairing): Promise<void>;
  clear(): Promise<void>;
}

export type Push = { ev: "locked" } | { ev: "items" } | { ev: "update"; ext: string };

export interface LinkEnd {
  /** The app answered at least once on this link. */
  answered: boolean;
  offline: boolean;
  missing: boolean;
  /** The owner quit the app. */
  quit?: boolean;
}

export interface ClientOptions {
  transport: Transport;
  store: PairingStore;
  /** `version_name` of the running extension. */
  version: string;
  onStatus(s: ClientStatus): void;
  onPush(p: Push): void;
  /** The app reported which extension version is on disk. */
  onDiskVersion(ext: string): void;
  /** A link ended, for reconnect decisions. */
  onLinkEnd(end: LinkEnd): void;
  /** Overrides for tests. */
  pairingMs?: number;
  entropy?: Entropy;
}

/** Where nonces and key pairs come from. Tests pass fixed ones to replay crates/bridge/tests/vectors.json. */
export interface Entropy {
  bytes(n: number): Uint8Array;
  ecdhPair(): Promise<c.EcdhPair>;
}

const systemEntropy: Entropy = { bytes: randomBytes, ecdhPair: c.ecdhPair };

const MAX_FRAME = 1024 * 1024;
const NONCE = 32;
const PAIR_MS = 120_000;

type Phase =
  | "hello"
  | "locked"
  | "unpaired"
  | "pair_commit"
  | "pair_wait"
  | "proof"
  | "session";

interface Pending {
  op: Op;
  resolve(v: unknown): void;
  reject(e: ClientError): void;
  timer: ReturnType<typeof setTimeout>;
}

interface Active {
  link: Link;
  phase: Phase;
  nonceE: Uint8Array;
  pairing: Pairing | null;
  answered: boolean;
  offline: boolean;
  quit: boolean;
  /** The app refused pairing; it closes the link next. */
  denied: boolean;
  closed: boolean;
  /** Frames are handled strictly in arrival order. */
  queue: Promise<void>;
  pair: { ecdh: c.EcdhPair; nonce: Uint8Array; timer: ReturnType<typeof setTimeout>; key: Uint8Array | null } | null;
  session: { keys: c.SessionKeys; send: number; recv: number; out: Promise<void> } | null;
  pending: Map<number, Pending>;
  nextId: number;
}

const MISSING = [/not found/i, /forbidden/i, /failed to start/i];

export class Client {
  private active: Active | null = null;
  private status: ClientStatus = { state: "idle", code: null, denied: false, autofill: false };
  private waiters: Array<() => void> = [];
  /** Pair as soon as a link says unpaired. */
  private wantPair = false;

  private readonly entropy: Entropy;

  constructor(private readonly o: ClientOptions) {
    this.entropy = o.entropy ?? systemEntropy;
  }

  get current(): ClientStatus {
    return this.status;
  }

  get connected(): boolean {
    return this.active !== null;
  }

  /** Opens a link if there is none. */
  connect(): void {
    if (this.active) return;
    const holder: { a: Active | null } = { a: null };
    let link: Link;
    try {
      link = this.o.transport({
        message: (f) => holder.a && this.receive(holder.a, f),
        closed: (reason) => holder.a && this.ended(holder.a, reason),
      });
    } catch (e) {
      this.set({ state: "missing", code: null });
      this.o.onLinkEnd({ answered: false, offline: false, missing: true });
      return;
    }
    const a: Active = {
      link,
      phase: "hello",
      nonceE: new Uint8Array(0),
      pairing: null,
      answered: false,
      offline: false,
      quit: false,
      denied: false,
      closed: false,
      queue: Promise.resolve(),
      pair: null,
      session: null,
      pending: new Map(),
      nextId: 1,
    };
    holder.a = a;
    this.active = a;
    this.set({ state: "connecting", code: null });
    a.queue = a.queue.then(() => this.hello(a)).catch(() => this.fail(a));
  }

  /** Starts pairing. Only after a click in the extension. */
  pair(): void {
    const a = this.active;
    if (!a || a.closed) {
      this.wantPair = true;
      this.connect();
      return;
    }
    if (a.phase === "unpaired") a.queue = a.queue.then(() => this.pairBegin(a)).catch(() => this.fail(a));
    else if (a.phase === "hello") this.wantPair = true;
  }

  cancelPair(): void {
    const a = this.active;
    if (!a || (a.phase !== "pair_commit" && a.phase !== "pair_wait")) return;
    this.restart(a);
  }

  /** Brings the app to the front. Allowed at any time. */
  openApp(): void {
    const a = this.active;
    if (!a || a.closed) return;
    if (a.phase === "session") {
      this.request("open", {}).catch(() => undefined);
      return;
    }
    this.post(a, { t: "open" });
  }

  /** Resolves once the state is no longer `connecting`, or after `ms`. */
  settled(ms: number): Promise<void> {
    if (this.status.state !== "connecting") return Promise.resolve();
    return new Promise((resolve) => {
      const done = () => {
        clearTimeout(timer);
        resolve();
      };
      const timer = setTimeout(() => {
        this.waiters = this.waiters.filter((w) => w !== done);
        resolve();
      }, ms);
      this.waiters.push(done);
    });
  }

  async request<K extends Op>(op: K, args: Ops[K]["in"]): Promise<Ops[K]["out"]> {
    await this.settled(5000);
    const a = this.active;
    if (!a || a.closed || a.phase !== "session" || !a.session) throw new ClientError(this.notReady());
    const i = a.nextId++;
    const body = JSON.stringify({ ...args, i, op });
    return new Promise<Ops[K]["out"]>((resolve, reject) => {
      const timer = setTimeout(() => {
        if (a.pending.delete(i)) reject(new ClientError("timeout"));
      }, timeoutFor(op));
      a.pending.set(i, { op, resolve: resolve as (v: unknown) => void, reject, timer });
      this.sendSealed(a, body);
    });
  }

  private notReady() {
    switch (this.status.state) {
      case "locked":
        return "locked" as const;
      case "unpaired":
      case "pairing":
        return "unpaired" as const;
      case "missing":
        return "missing" as const;
      default:
        return "offline" as const;
    }
  }

  private set(patch: Partial<ClientStatus>) {
    const next = { ...this.status, ...patch };
    if (next.state !== "pairing") next.code = null;
    if (next.state !== "connecting" && next.state !== "unpaired" && next.state !== "pairing") this.wantPair = false;
    const changed = (Object.keys(next) as Array<keyof ClientStatus>).some((k) => next[k] !== this.status[k]);
    this.status = next;
    if (next.state !== "connecting") {
      const w = this.waiters;
      this.waiters = [];
      w.forEach((f) => f());
    }
    if (changed) this.o.onStatus(next);
  }

  private post(a: Active, frame: Obj) {
    if (a.closed) return;
    const text = JSON.stringify(frame);
    if (text.length > MAX_FRAME) throw new Error("frame too large");
    try {
      a.link.post(frame);
    } catch {
      // The port is already gone; its disconnect event says why.
    }
  }

  private async hello(a: Active) {
    a.pairing = await this.o.store.load();
    a.nonceE = this.entropy.bytes(NONCE);
    a.phase = "hello";
    a.session = null;
    const frame: Obj = { t: "hello", v: 1, ext: this.o.version, nonce: toBase64(a.nonceE) };
    if (a.pairing) frame.id = a.pairing.id;
    this.post(a, frame);
  }

  private receive(a: Active, frame: unknown) {
    if (a.closed) return;
    a.queue = a.queue.then(() => this.handle(a, frame)).catch(() => this.fail(a));
  }

  private async handle(a: Active, f: unknown) {
    if (a.closed) return;
    if (!isObj(f) || typeof f.t !== "string") throw new Error("bad frame");
    if (f.t === "offline") {
      a.offline = true;
      this.drop(a, undefined, true);
      return;
    }
    // In any phase, session included: the app is going away and must not be started again by us.
    if (f.t === "quit") {
      a.quit = true;
      this.drop(a, undefined, true);
      return;
    }
    a.answered = true;
    switch (f.t) {
      case "locked":
        if (a.phase === "session") throw new Error("plain frame in session");
        this.disk(f.ext);
        this.endPairing(a);
        a.phase = "locked";
        this.set({ state: "locked" });
        return;
      case "ready":
        if (a.phase === "session") throw new Error("plain frame in session");
        this.endPairing(a);
        await this.hello(a);
        this.set({ state: "connecting" });
        return;
      case "unpaired":
        if (a.phase !== "hello") throw new Error("unexpected unpaired");
        this.disk(f.ext);
        if (a.pairing) {
          await this.o.store.clear();
          a.pairing = null;
        }
        a.phase = "unpaired";
        this.set({ state: "unpaired" });
        if (this.wantPair) {
          this.wantPair = false;
          await this.pairBegin(a);
        }
        return;
      case "challenge":
        return this.challenge(a, f);
      case "session":
        if (a.phase !== "proof") throw new Error("unexpected session");
        a.phase = "session";
        this.set({ state: "ready", denied: false });
        this.afterSession();
        return;
      case "pair_key":
        return this.pairKey(a, f);
      case "paired":
        return this.paired(a, f);
      case "denied":
        // A late answer to a request we already gave up on.
        if (a.phase === "unpaired") return;
        if (a.phase !== "pair_commit" && a.phase !== "pair_wait") throw new Error("unexpected denied");
        this.endPairing(a);
        a.phase = "unpaired";
        a.denied = true;
        this.set({ state: "unpaired", denied: true });
        return;
      case "m":
        return this.sealed(a, f);
      default:
        throw new Error("unknown frame");
    }
  }

  private disk(ext: unknown) {
    if (isReleaseVersion(ext)) this.o.onDiskVersion(ext);
  }

  private async challenge(a: Active, f: Obj) {
    if (a.phase !== "hello" || !a.pairing) throw new Error("unexpected challenge");
    const nonceA = fromBase64(f.nonce as string);
    const mac = fromBase64(f.mac as string);
    if (nonceA.length < 16 || nonceA.length > 64 || mac.length !== 32) throw new Error("bad challenge");
    const k = a.pairing.key;
    if (!(await c.verifyAppMac(k, mac, a.nonceE, nonceA))) {
      // The app knows our id but not our key: that pairing is gone for good.
      await this.o.store.clear();
      throw new Error("bad challenge mac");
    }
    const proof = await c.extMac(k, a.nonceE, nonceA);
    a.session = { keys: await c.sessionKeys(k, a.nonceE, nonceA), send: 0, recv: 0, out: Promise.resolve() };
    a.phase = "proof";
    this.post(a, { t: "proof", mac: toBase64(proof) });
  }

  private async pairBegin(a: Active) {
    if (a.closed || a.phase !== "unpaired") return;
    const ecdh = await this.entropy.ecdhPair();
    // Its own nonce, not the hello nonce: see crates/bridge/tests/vectors.json.
    const nonce = this.entropy.bytes(NONCE);
    const commit = await c.pairCommit(ecdh.publicRaw, nonce);
    const timer = setTimeout(() => {
      if (this.active === a && (a.phase === "pair_commit" || a.phase === "pair_wait")) {
        this.set({ denied: true });
        this.restart(a);
      }
    }, this.o.pairingMs ?? PAIR_MS);
    a.pair = { ecdh, nonce, timer, key: null };
    a.phase = "pair_commit";
    this.set({ state: "pairing", code: null, denied: false });
    this.post(a, { t: "pair", commit: toBase64(commit) });
  }

  private async pairKey(a: Active, f: Obj) {
    if (a.phase !== "pair_commit" || !a.pair) throw new Error("unexpected pair_key");
    const pubA = fromBase64(f.pub as string);
    const nonceA = fromBase64(f.nonce as string);
    if (!c.isP256Point(pubA) || nonceA.length < 16 || nonceA.length > 64) throw new Error("bad pair_key");
    const pubE = a.pair.ecdh.publicRaw;
    if (equalBytes(pubA, pubE)) throw new Error("reflected key");
    const t = await c.pairTranscript(pubE, a.pair.nonce, pubA, nonceA);
    const shared = await c.ecdh(a.pair.ecdh.privateKey, pubA);
    a.pair.key = await c.pairKey(shared, t);
    shared.fill(0);
    a.phase = "pair_wait";
    this.post(a, { t: "pair_open", pub: toBase64(pubE), nonce: toBase64(a.pair.nonce) });
    this.set({ state: "pairing", code: c.pairCode(t) });
  }

  private async paired(a: Active, f: Obj) {
    if (a.phase !== "pair_wait" || !a.pair?.key) throw new Error("unexpected paired");
    if (!isId(f.id)) throw new Error("bad id");
    // endPairing wipes the pairing state, so keep a copy for the store.
    const key = a.pair.key.slice();
    this.endPairing(a);
    await this.o.store.save({ id: f.id, key });
    key.fill(0);
    await this.hello(a);
    this.set({ state: "connecting", denied: false });
  }

  private endPairing(a: Active) {
    if (!a.pair) return;
    clearTimeout(a.pair.timer);
    a.pair.key?.fill(0);
    a.pair = null;
  }

  private sendSealed(a: Active, body: string) {
    const s = a.session;
    if (!s || a.closed) return;
    const counter = s.send++;
    // Counters must arrive in order, so encryption is chained.
    s.out = s.out
      .then(async () => {
        const d = await c.seal(s.keys.e2a, counter, utf8(body));
        if (this.active === a && a.session === s) this.post(a, { t: "m", d: toBase64(d) });
      })
      .catch(() => this.fail(a));
  }

  private async sealed(a: Active, f: Obj) {
    const s = a.session;
    if (a.phase !== "session" || !s) throw new Error("unexpected sealed frame");
    if (!isStr(f.d, MAX_FRAME * 2, 1)) throw new Error("bad sealed frame");
    const counter = s.recv++;
    const plain = await c.open(s.keys.a2e, counter, fromBase64(f.d));
    const inner: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(plain));
    if (!isObj(inner)) throw new Error("bad inner");
    if (typeof inner.ev === "string") return this.push(a, inner);
    if (typeof inner.i !== "number") throw new Error("bad inner");
    const p = a.pending.get(inner.i);
    if (!p) return;
    a.pending.delete(inner.i);
    clearTimeout(p.timer);
    if (inner.ok === true) {
      try {
        p.resolve(parseReply(p.op, inner));
      } catch (e) {
        p.reject(e instanceof ClientError ? e : new ClientError("invalid"));
      }
    } else {
      const err = APP_ERRORS.includes(inner.error as AppError) ? (inner.error as AppError) : "invalid";
      p.reject(new ClientError(err));
    }
  }

  private async push(a: Active, inner: Obj) {
    switch (inner.ev) {
      case "locked":
        this.rejectAll(a, "locked");
        a.session = null;
        this.set({ state: "locked" });
        this.o.onPush({ ev: "locked" });
        await this.hello(a);
        return;
      case "items":
        this.o.onPush({ ev: "items" });
        // Settings such as autofill may have changed along with the vault.
        this.afterSession();
        return;
      case "update":
        if (isReleaseVersion(inner.ext)) {
          this.o.onPush({ ev: "update", ext: inner.ext });
          this.o.onDiskVersion(inner.ext);
        }
        return;
      default:
        return;
    }
  }

  private afterSession() {
    this.request("status", {})
      .then((s) => {
        this.set({ autofill: s.autofill });
        this.disk(s.ext);
      })
      .catch(() => undefined);
  }

  private rejectAll(a: Active, code: "locked" | "closed") {
    for (const p of a.pending.values()) {
      clearTimeout(p.timer);
      p.reject(new ClientError(code));
    }
    a.pending.clear();
  }

  /** The app keeps one pairing request alive until it runs out, so a fresh link is the clean way back. */
  private restart(a: Active) {
    this.drop(a, undefined, true);
    this.connect();
  }

  private fail(a: Active) {
    if (!a.closed) this.drop(a, undefined, true);
  }

  /** Queued behind frames that arrived first: the app may answer `denied` and hang up at once. */
  private ended(a: Active, reason: string | undefined) {
    a.queue = a.queue.then(() => {
      if (!a.closed) this.drop(a, reason, false);
    });
  }

  private drop(a: Active, reason: string | undefined, closeLink: boolean) {
    a.closed = true;
    this.endPairing(a);
    this.rejectAll(a, "closed");
    a.session = null;
    if (closeLink) {
      try {
        a.link.close();
      } catch {
        // Already gone.
      }
    }
    if (this.active !== a) return;
    this.active = null;
    if (a.denied) {
      // Not a lost link: the app answered and ended the request. The next demand reconnects.
      this.set({ state: "unpaired", denied: true });
      return;
    }
    const missing = !a.answered && !a.offline && reason !== undefined && MISSING.some((r) => r.test(reason));
    this.set({ state: missing ? "missing" : "offline", code: null });
    this.o.onLinkEnd({ answered: a.answered, offline: a.offline, missing, ...(a.quit ? { quit: true } : {}) });
  }
}
