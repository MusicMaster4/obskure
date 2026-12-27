// The protocol state machine: a byte-exact replay of the Rust transcript, then every path against a fake app.
import { describe, expect, test } from "bun:test";
import vectors from "../../../crates/bridge/tests/vectors.json";
import { Client, type ClientOptions, type ClientStatus, type Entropy, type LinkEnd, type LinkHandlers, type Push } from "../../src/background/client";
import { ClientError } from "../../src/background/ops";
import { fromBase64 } from "../../src/shared/bytes";
import { FakeApp, MemoryStore } from "./fake-app";

const b = fromBase64;

async function until(cond: () => boolean, ms = 2000): Promise<void> {
  const end = Date.now() + ms;
  while (!cond()) {
    if (Date.now() > end) throw new Error("timed out waiting");
    await new Promise((r) => setTimeout(r, 2));
  }
}

function harness(app: FakeApp, extra: Partial<ClientOptions> = {}) {
  const store = new MemoryStore();
  const statuses: ClientStatus[] = [];
  const pushes: Push[] = [];
  const disks: string[] = [];
  const ends: LinkEnd[] = [];
  const client = new Client({
    transport: app.transport,
    store,
    version: "0.1.0",
    onStatus: (s) => statuses.push(s),
    onPush: (p) => pushes.push(p),
    onDiskVersion: (d) => disks.push(d),
    onLinkEnd: (e) => ends.push(e),
    ...extra,
  });
  const state = () => client.current.state;
  return { client, store, statuses, pushes, disks, ends, state };
}

describe("replays crates/bridge/tests/vectors.json", () => {
  test("every frame the extension sends matches, byte for byte", async () => {
    const v = vectors;
    const priv = await crypto.subtle.importKey("jwk", v.ext.jwk as JsonWebKey, { name: "ECDH", namedCurve: "P-256" }, false, ["deriveBits"]);
    const draws = [b(v.ext.hello_nonce_unpaired), b(v.ext.pair_nonce), b(v.ext.hello_nonce)];
    const entropy: Entropy = {
      bytes: (n) => {
        const next = draws.shift();
        if (!next || next.length !== n) throw new Error("unexpected draw");
        return next;
      },
      ecdhPair: async () => ({ privateKey: priv, publicRaw: b(v.ext.pub) }),
    };
    const sent: unknown[] = [];
    let h: LinkHandlers | null = null;
    const store = new MemoryStore();
    const disks: string[] = [];
    const statuses: ClientStatus[] = [];
    const client = new Client({
      transport: (handlers) => {
        h = handlers;
        return { post: (f) => void sent.push(JSON.parse(JSON.stringify(f))), close: () => undefined };
      },
      store,
      version: "1.0.4",
      entropy,
      onStatus: (s) => statuses.push(s),
      onPush: () => undefined,
      onDiskVersion: (d) => disks.push(d),
      onLinkEnd: () => undefined,
    });

    const frames = v.frames.filter((f) => f.from !== "host");
    client.connect();
    for (const f of frames) {
      if (f.from === "ext") {
        await until(() => sent.length > 0);
        expect(sent.shift()).toEqual(f.frame);
      } else {
        h!.message(f.frame);
        if (f.frame.t === "unpaired") {
          await until(() => client.current.state === "unpaired");
          client.pair();
        }
      }
    }
    await until(() => client.current.autofill);
    expect(sent).toEqual([]);
    expect(store.value?.id).toBe(v.id);
    expect(Buffer.from(store.value!.key).toString("base64")).toBe(v.K);
    expect(client.current.state).toBe("ready");
    expect(statuses.some((s) => s.state === "pairing" && s.code === v.code)).toBe(true);
    expect(disks).toEqual(["1.0.4", "1.0.4"]);
  });
});

describe("against a fake app", () => {
  test("pairs, opens a session and answers requests", async () => {
    const app = new FakeApp({ replies: { match: () => ({ ok: true, items: [{ id: "a1", title: "GitHub", username: "jubarte", otp: false, exact: true }] }) } });
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    expect(t.statuses.find((s) => s.state === "pairing" && s.code)?.code).toBe(app.lastCode!);
    const r = await t.client.request("match", { url: "https://github.com/login" });
    expect(r.items).toEqual([{ id: "a1", title: "GitHub", username: "jubarte", otp: false, exact: true }]);
    expect(t.store.value).not.toBeNull();
  });

  test("a known pairing goes straight to the session", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    const second = harness(app);
    second.store.value = t.store.value;
    second.client.connect();
    await until(() => second.state() === "ready");
    expect(app.link.seen.map((f) => f.t)).toEqual(["hello", "proof", "m"]);
  });

  test("locked, then ready, then the session", async () => {
    const app = new FakeApp({ locked: true, disk: "0.2.0" });
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "locked");
    expect(t.disks).toEqual(["0.2.0"]);
    await expect(t.client.request("match", { url: "https://a.example/" })).rejects.toEqual(new ClientError("locked"));
    app.unlock();
    await until(() => t.state() === "unpaired");
  });

  test("a vault that locks mid-session rejects waiting requests and says hello again", async () => {
    const app = new FakeApp({ replies: { search: () => ({ __noReply: true }) } });
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    const waiting = t.client.request("search", { q: "" });
    await until(() => app.link.seen.filter((f) => f.t === "m").length >= 2);
    app.lock();
    await expect(waiting).rejects.toEqual(new ClientError("locked"));
    await until(() => t.state() === "locked");
    expect(t.pushes).toContainEqual({ ev: "locked" });
    expect(app.link.seen.at(-1)?.t).toBe("hello");
  });

  test("a refused pairing ends as unpaired without a retry", async () => {
    const app = new FakeApp({ allow: "deny" });
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.client.current.denied && !t.client.connected);
    expect(t.state()).toBe("unpaired");
    expect(t.ends).toEqual([]);
    expect(t.store.value).toBeNull();
  });

  test("pairing that runs out starts a clean link", async () => {
    const app = new FakeApp({ allow: "wait" });
    const t = harness(app, { pairingMs: 60 });
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => app.lastCode !== null);
    await until(() => app.links.length === 2 && t.state() === "unpaired");
    expect(app.links[0]!.closed).toBe(true);
    expect(t.client.current.denied).toBe(true);
  });

  test("a wrong challenge mac closes the link and forgets the pairing", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.store.value = { id: "deadbeef", key: new Uint8Array(32).fill(7) };
    app.pairings.set("deadbeef", Buffer.alloc(32, 8));
    t.client.connect();
    await until(() => !t.client.connected);
    expect(t.store.value).toBeNull();
    expect(app.link.closed).toBe(true);
    expect(app.link.seen.map((f) => f.t)).toEqual(["hello"]);
  });

  test("a replayed or tampered session message closes the link", async () => {
    const app = new FakeApp({ replies: { generate: () => ({ ok: true, password: "x" }) } });
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    await t.client.request("generate", {});
    app.link.sealed({ ev: "items" }, 0);
    await until(() => !t.client.connected);
    expect(t.state()).toBe("offline");
    expect(t.ends.at(-1)).toEqual({ answered: true, offline: false, missing: false });
  });

  test("replies with the wrong shape are rejected as invalid", async () => {
    const app = new FakeApp({ replies: { fill: () => ({ ok: true, username: 5, password: "p" }), otp: () => ({ ok: false, error: "mismatch" }) } });
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    await expect(t.client.request("fill", { id: "a", url: "https://a.example/" })).rejects.toEqual(new ClientError("invalid"));
    await expect(t.client.request("otp", { id: "a", url: "https://a.example/" })).rejects.toEqual(new ClientError("mismatch"));
    expect(t.client.connected).toBe(true);
  });

  test("an unknown frame closes the link", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    app.link.send({ t: "surprise" });
    await until(() => !t.client.connected);
    expect(app.link.closed).toBe(true);
  });

  test("plain frames are refused once the session is up", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    app.link.send({ t: "locked", app: "0.1.0", ext: "0.1.0" });
    await until(() => !t.client.connected);
  });

  test("offline from the host and a missing host are told apart", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.connect();
    app.link.send({ t: "offline" });
    await until(() => !t.client.connected);
    expect(t.state()).toBe("offline");
    expect(t.ends.at(-1)).toEqual({ answered: false, offline: true, missing: false });

    t.client.connect();
    app.link.drop("Specified native messaging host not found.");
    await until(() => !t.client.connected);
    expect(t.state()).toBe("missing");
    expect(t.ends.at(-1)).toEqual({ answered: false, offline: false, missing: true });
  });

  test("update pushes report the version on disk", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    app.link.sealed({ ev: "update", ext: "0.3.0-testing.2" });
    app.link.sealed({ ev: "update", ext: "<script>" });
    await until(() => t.pushes.some((p) => p.ev === "update"));
    expect(t.pushes.filter((p) => p.ev === "update")).toEqual([{ ev: "update", ext: "0.3.0-testing.2" }]);
    expect(t.disks).toContain("0.3.0-testing.2");
    expect(t.disks).not.toContain("<script>");
  });

  test("an items push also refreshes the settings, autofill included", async () => {
    let calls = 0;
    const app = new FakeApp({ replies: { status: () => ({ ok: true, version: "0.1.0", ext: "0.1.0", count: 1, autofill: ++calls > 1 }) } });
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => calls === 1);
    expect(t.client.current.autofill).toBe(false);
    app.link.sealed({ ev: "items" });
    await until(() => t.client.current.autofill);
    expect(calls).toBe(2);
    expect(t.pushes).toContainEqual({ ev: "items" });
  });

  test("requests while not connected fail at once with the reason", async () => {
    const t = harness(new FakeApp());
    await expect(t.client.request("status", {})).rejects.toEqual(new ClientError("offline"));
  });

  test("Connect without a link opens one and pairs once it is unpaired", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.pair();
    await until(() => t.state() === "ready");
    expect(app.link.seen.map((f) => f.t).slice(0, 3)).toEqual(["hello", "pair", "pair_open"]);
  });
});

describe("the app says it quits", () => {
  test("in a session, the link ends as a quit", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    t.client.pair();
    await until(() => t.state() === "ready");
    app.link.send({ t: "quit" });
    await until(() => !t.client.connected);
    expect(t.ends.at(-1)?.quit).toBe(true);
  });

  test("before the session too, locked or unpaired", async () => {
    for (const locked of [true, false]) {
      const app = new FakeApp({ locked });
      const t = harness(app);
      t.client.connect();
      await until(() => t.state() === (locked ? "locked" : "unpaired"));
      app.link.send({ t: "quit" });
      await until(() => !t.client.connected);
      expect(t.ends.at(-1)?.quit).toBe(true);
    }
  });

  test("an ordinary drop is not a quit", async () => {
    const app = new FakeApp();
    const t = harness(app);
    t.client.connect();
    await until(() => t.state() === "unpaired");
    app.link.drop();
    await until(() => !t.client.connected);
    expect(t.ends.at(-1)?.quit).toBeUndefined();
  });
});
