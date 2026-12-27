// A stand-in for obskure-host.exe plus obskure.exe, for end-to-end tests only.
// Chrome starts it through host.cmd. It reads its vault and settings from
// $OBSKURE_FAKE_DIR/config.json (re-read while running, so tests can lock,
// unlock or change items) and appends every frame to log.jsonl.
//
// The saving rules of docs/PROTOCOL.md are kept in vault.json, which outlives
// one connection: recent passwords, automatic saves, and with `store` the
// logins saved from the browser. `legacy` answers like an app from before
// signup and automatic saving: no `auto`, no `emails` or `undo`, and
// unknown request fields refused.
import { createCipheriv, createDecipheriv, createECDH, createHash, createHmac, hkdfSync, randomBytes, timingSafeEqual } from "node:crypto";
import { appendFileSync, existsSync, readFileSync, watchFile, writeFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.env.OBSKURE_FAKE_DIR;
if (!dir) process.exit(2);
const CONFIG = join(dir, "config.json");
const PAIRINGS = join(dir, "pairings.json");
const LOG = join(dir, "log.jsonl");
const VAULT = join(dir, "vault.json");
const CONN = randomBytes(4).toString("hex");
const AUTO_MS = 10 * 60_000;
const UNDO_MS = 120_000;
const AUTO_MAX = 10;

const readJson = (p, fallback) => {
  try {
    return JSON.parse(readFileSync(p, "utf8"));
  } catch {
    return fallback;
  }
};
const config = () => ({
  locked: false,
  disk: "0.1.0",
  autofill: true,
  allow: "allow",
  offline: false,
  items: [],
  autoSave: true,
  defaultEmail: "",
  emails: [],
  legacy: false,
  store: false,
  refuseAuto: false,
  ...readJson(CONFIG, {}),
});
const vault = () => ({ saved: [], generated: [], autoSaves: [], ...readJson(VAULT, {}) });
const keep = (v) => writeFileSync(VAULT, JSON.stringify(v));
const log = (entry) => appendFileSync(LOG, `${JSON.stringify({ at: Date.now(), ...entry })}\n`);

const sha = (...p) => createHash("sha256").update(Buffer.concat(p)).digest();
const hmac = (k, ...p) => createHmac("sha256", k).update(Buffer.concat(p)).digest();
const hkdf = (ikm, salt, info) => Buffer.from(hkdfSync("sha256", ikm, salt, info, 32));
const b64 = (x) => x.toString("base64");
const unb64 = (s) => Buffer.from(String(s), "base64");
const iv = (n) => {
  const out = Buffer.alloc(12);
  out.writeBigUInt64BE(BigInt(n), 4);
  return out;
};

function send(frame) {
  const body = Buffer.from(JSON.stringify(frame), "utf8");
  const head = Buffer.alloc(4);
  head.writeUInt32LE(body.length, 0);
  process.stdout.write(Buffer.concat([head, body]));
  const shown = frame.t === "m" ? { t: "m" } : frame;
  log({ dir: "out", frame: shown });
}

const state = {
  nonceE: null,
  pair: null,
  challenge: null,
  session: null,
  toldLocked: false,
  lastLocked: null,
  lastItems: null,
  lastUpdate: null,
  lastKick: null,
  lastQuit: null,
  started: false,
  waiting: null,
};

function sealed(inner) {
  const s = state.session;
  const c = createCipheriv("aes-256-gcm", s.a2e, iv(s.send++));
  send({ t: "m", d: b64(Buffer.concat([c.update(JSON.stringify(inner)), c.final(), c.getAuthTag()])) });
  log({ dir: "out", inner: inner.ev ? inner : { i: inner.i, ok: inner.ok, error: inner.error } });
}

function fail(why) {
  log({ dir: "close", why });
  process.exit(0);
}

const host = (u) => u.hostname.replace(/^www\./, "");
const site = (h) => (/^[\d.]+$/.test(h) || !h.includes(".") ? h : h.split(".").slice(-2).join("."));

function matches(item, raw) {
  let page;
  try {
    page = new URL(raw);
  } catch {
    return null;
  }
  for (const saved of item.urls) {
    const u = new URL(saved);
    if (page.protocol === "http:" && u.protocol !== "http:" && !["localhost", "127.0.0.1"].includes(page.hostname)) continue;
    if (host(u) === host(page) && u.port === page.port) return "exact";
    if (site(host(u)) === site(host(page))) return "site";
  }
  return null;
}

/** docs/PROTOCOL.md, saving rules: when the app saves without asking. */
function autoFor(cfg, v, req, same) {
  if (!cfg.autoSave) return false;
  if (v.autoSaves.filter((a) => Date.now() - a.at < AUTO_MS).length >= AUTO_MAX) return false;
  if (!same) return true;
  const h = host(new URL(req.url));
  if (v.generated.some((g) => g.host === h && g.password === req.password)) return true;
  return v.autoSaves.some((a) => a.id === same.id && !a.undone && Date.now() - a.at < AUTO_MS);
}

/** Generated for no page yet; `keep` accepts only these. */
const MADE = [];

const KNOWN = {
  check: ["url", "username", "password"],
  save: ["url", "title", "username", "password", "id"],
  generate: ["length", "symbols"],
};

function answer(req) {
  const cfg = config();
  const v = vault();
  const items = cfg.store ? [...v.saved, ...cfg.items.filter((x) => !v.saved.some((s) => s.id === x.id))] : cfg.items;
  const byId = (id) => items.find((x) => x.id === id);
  if (cfg.legacy) {
    if (req.op === "emails" || req.op === "undo" || req.op === "keep") return { ok: false, error: "invalid" };
    const known = KNOWN[req.op];
    if (known && Object.keys(req).some((k) => k !== "i" && k !== "op" && !known.includes(k))) return { ok: false, error: "invalid" };
  }
  switch (req.op) {
    case "status":
      return { ok: true, version: "0.1.0", ext: cfg.disk, count: items.length, autofill: cfg.autofill };
    case "match": {
      const found = items.map((x) => ({ x, m: matches(x, req.url) })).filter((r) => r.m);
      found.sort((a, b) => (a.m === b.m ? 0 : a.m === "exact" ? -1 : 1));
      return { ok: true, items: found.map(({ x, m }) => ({ id: x.id, title: x.title, username: x.username, otp: !!x.otp, exact: m === "exact" })) };
    }
    case "fill": {
      const x = byId(req.id);
      if (!x) return { ok: false, error: "not_found" };
      if (!matches(x, req.url)) return { ok: false, error: "mismatch" };
      return { ok: true, username: x.username, password: x.password, ...(x.otp ? { otp: x.otp } : {}) };
    }
    case "otp": {
      const x = byId(req.id);
      if (!x?.otp) return { ok: false, error: "not_found" };
      if (!matches(x, req.url)) return { ok: false, error: "mismatch" };
      return { ok: true, code: x.otp, remaining: 20 };
    }
    case "check": {
      const same = items.find((x) => matches(x, req.url) && x.username === req.username);
      const auto = cfg.legacy ? {} : { auto: autoFor(cfg, v, req, same) };
      if (!same) return { ok: true, action: "save", title: new URL(req.url).hostname, ...auto };
      if (same.password === req.password) return { ok: true, action: "none", title: same.title, ...(cfg.legacy ? {} : { auto: false }) };
      return { ok: true, action: "update", id: same.id, title: same.title, ...auto };
    }
    case "save": {
      const same = req.id ? byId(req.id) : items.find((x) => matches(x, req.url) && x.username === req.username);
      // `refuseAuto` stands for the rules changing between check and save.
      if (req.auto && (cfg.refuseAuto || !autoFor(cfg, v, req, same))) return { ok: false, error: "busy" };
      const id = req.id ?? (cfg.store ? `new${v.saved.length + v.autoSaves.length + 1}` : "new1");
      if (req.auto) v.autoSaves.push({ id, at: Date.now(), conn: CONN, fresh: !same, prev: same?.password ?? null });
      if (cfg.store) {
        const item = { id, title: req.title, username: req.username, password: req.password, urls: [new URL(req.url).origin] };
        v.saved = [...v.saved.filter((x) => x.id !== id), same ? { ...same, password: req.password } : item];
      }
      keep(v);
      if (cfg.store) setTimeout(() => state.session && sealed({ ev: "items" }), 20);
      return { ok: true, id };
    }
    case "undo": {
      const a = v.autoSaves.find((x) => x.id === req.id && x.conn === CONN && !x.undone && Date.now() - x.at < UNDO_MS);
      if (!a) return { ok: false, error: "invalid" };
      a.undone = true;
      if (cfg.store) v.saved = a.fresh ? v.saved.filter((x) => x.id !== a.id) : v.saved.map((x) => (x.id === a.id ? { ...x, password: a.prev } : x));
      keep(v);
      return { ok: true };
    }
    case "generate": {
      const length = req.length ?? 20;
      const password = (req.symbols === false ? "Gen0" : "Gen-") + "x".repeat(Math.max(4, length - 4));
      if (req.url) {
        v.generated.push({ host: host(new URL(req.url)), password, at: Date.now() });
        keep(v);
      } else MADE.push(password);
      return { ok: true, password };
    }
    case "keep":
      if (!MADE.includes(req.password)) return { ok: false, error: "invalid" };
      v.generated.push({ host: host(new URL(req.url)), password: req.password, at: Date.now() });
      keep(v);
      return { ok: true };
    case "emails":
      return { ok: true, default: cfg.defaultEmail || null, emails: cfg.emails.filter((e) => e !== cfg.defaultEmail).slice(0, 4) };
    case "search": {
      const q = String(req.q).toLowerCase();
      const found = items.filter((x) => !q || x.title.toLowerCase().includes(q) || x.username.toLowerCase().includes(q));
      return { ok: true, items: found.slice(0, 50).map((x) => ({ id: x.id, title: x.title, username: x.username, host: host(new URL(x.urls[0])), otp: !!x.otp })) };
    }
    case "copy":
      return { ok: true, seconds: 30 };
    case "open":
    case "lock":
      return { ok: true };
    default:
      return { ok: false, error: "invalid" };
  }
}

/** The person at the app clicks Allow or Deny; tests set config.allow, possibly later. */
function decide() {
  const cfg = config();
  const key = state.waiting;
  if (!key || cfg.allow === "wait") return;
  state.waiting = null;
  if (cfg.allow === "deny") {
    send({ t: "denied" });
    return fail("denied");
  }
  const id = randomBytes(16).toString("hex");
  writeFileSync(PAIRINGS, JSON.stringify({ ...readJson(PAIRINGS, {}), [id]: b64(key) }));
  send({ t: "paired", id });
}

function onFrame(f) {
  log({ dir: "in", frame: f.t === "m" ? { t: "m" } : f });
  if (f.t === "open") return;
  const cfg = config();
  if (state.session) {
    if (f.t !== "m") return fail("plain frame in session");
    const s = state.session;
    const d = unb64(f.d);
    let req;
    try {
      const dec = createDecipheriv("aes-256-gcm", s.e2a, iv(s.recv++));
      dec.setAuthTag(d.subarray(d.length - 16));
      req = JSON.parse(Buffer.concat([dec.update(d.subarray(0, d.length - 16)), dec.final()]).toString("utf8"));
    } catch {
      return fail("tampered");
    }
    log({ dir: "in", req });
    if (req.op === "lock") {
      sealed({ i: req.i, ok: true });
      writeFileSync(CONFIG, JSON.stringify({ ...readJson(CONFIG, {}), locked: true }));
      return;
    }
    return sealed({ i: req.i, ...answer(req) });
  }
  if (cfg.locked) {
    state.toldLocked = true;
    return send({ t: "locked", app: "0.1.0", ext: cfg.disk });
  }
  const pairings = readJson(PAIRINGS, {});
  switch (f.t) {
    case "hello": {
      state.nonceE = unb64(f.nonce);
      state.toldLocked = false;
      const key = f.id && pairings[f.id] ? unb64(pairings[f.id]) : null;
      if (!key) return send({ t: "unpaired", app: "0.1.0", ext: cfg.disk });
      const nonceA = randomBytes(32);
      state.challenge = { key, nonceA };
      return send({ t: "challenge", nonce: b64(nonceA), mac: b64(hmac(key, Buffer.from("app"), state.nonceE, nonceA)) });
    }
    case "pair": {
      const ecdh = createECDH("prime256v1");
      ecdh.generateKeys();
      state.pair = { ecdh, nonceA: randomBytes(32), commit: unb64(f.commit) };
      return send({ t: "pair_key", pub: b64(ecdh.getPublicKey()), nonce: b64(state.pair.nonceA) });
    }
    case "pair_open": {
      const p = state.pair;
      if (!p) return fail("pair_open without pair");
      const pubE = unb64(f.pub);
      const nonceE = unb64(f.nonce);
      if (!timingSafeEqual(sha(pubE, nonceE), p.commit)) return fail("commitment");
      const t = sha(Buffer.from("obskure pair v1"), pubE, nonceE, p.ecdh.getPublicKey(), p.nonceA);
      const key = hkdf(p.ecdh.computeSecret(pubE), t, "obskure/v1/pair");
      const code = String(t.readUInt32BE(0) % 1_000_000).padStart(6, "0");
      log({ dir: "pairing", code: `${code.slice(0, 3)} ${code.slice(3)}` });
      state.waiting = key;
      return decide();
    }
    case "proof": {
      const c = state.challenge;
      if (!c) return fail("proof without challenge");
      if (!timingSafeEqual(hmac(c.key, Buffer.from("ext"), state.nonceE, c.nonceA), unb64(f.mac))) return fail("proof");
      const salt = Buffer.concat([state.nonceE, c.nonceA]);
      state.session = { e2a: hkdf(c.key, salt, "obskure/v1/e2a"), a2e: hkdf(c.key, salt, "obskure/v1/a2e"), send: 0, recv: 0 };
      return send({ t: "session" });
    }
    default:
      return fail(`unexpected ${f.t}`);
  }
}

// Tests change config.json to lock, unlock, edit items or announce an update.
function onConfigChange() {
  const cfg = config();
  // Like the app quitting: the extension has to reconnect.
  if (state.started && cfg.kick !== state.lastKick) fail("kicked");
  // The owner quits from the tray: the app says so first, in any state.
  if (state.started && cfg.quit !== state.lastQuit) {
    send({ t: "quit" });
    state.lastQuit = cfg.quit;
    setTimeout(() => fail("quit"), 50);
    return;
  }
  state.lastKick = cfg.kick;
  state.lastQuit = cfg.quit;
  state.started = true;
  if (state.lastLocked !== null && cfg.locked !== state.lastLocked) {
    if (cfg.locked && state.session) {
      sealed({ ev: "locked" });
      state.session = null;
      state.toldLocked = true;
    } else if (!cfg.locked && state.toldLocked) {
      state.toldLocked = false;
      send({ t: "ready" });
    }
  }
  const items = JSON.stringify(cfg.items);
  if (state.lastItems !== null && items !== state.lastItems && state.session) sealed({ ev: "items" });
  if (state.lastUpdate !== cfg.update && cfg.update && state.session) sealed({ ev: "update", ext: cfg.update });
  decide();
  state.lastLocked = cfg.locked;
  state.lastItems = items;
  state.lastUpdate = cfg.update;
}

if (config().offline) {
  log({ dir: "start", offline: true });
  send({ t: "offline" });
  setTimeout(() => process.exit(0), 50);
} else {
  log({ dir: "start", args: process.argv.slice(2) });
  onConfigChange();
  if (existsSync(CONFIG)) watchFile(CONFIG, { interval: 100 }, onConfigChange);
  let buf = Buffer.alloc(0);
  process.stdin.on("data", (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.length >= 4) {
      const len = buf.readUInt32LE(0);
      if (len > 1024 * 1024) return fail("too large");
      if (buf.length < 4 + len) break;
      const body = buf.subarray(4, 4 + len);
      buf = buf.subarray(4 + len);
      onFrame(JSON.parse(body.toString("utf8")));
    }
  });
  process.stdin.on("end", () => process.exit(0));
}
