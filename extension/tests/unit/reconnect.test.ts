import { describe, expect, test } from "bun:test";
import { DELAYS, MISSING_WAIT, OFFLINE_WAIT, Reconnect, STABLE_MS, type RetryState } from "../../src/background/reconnect";

function setup() {
  let now = 1_000_000;
  let connected = false;
  const connects: number[] = [];
  const scheduled: Array<number | null> = [];
  const persisted: RetryState[] = [];
  const r = new Reconnect({
    connect: () => {
      connects.push(now);
      connected = true;
    },
    connected: () => connected,
    schedule: (at) => scheduled.push(at),
    persist: (s) => persisted.push(s),
    now: () => now,
  });
  return {
    r,
    connects,
    scheduled,
    persisted,
    advance: (ms: number) => (now += ms),
    drop: () => (connected = false),
    get now() {
      return now;
    },
  };
}

describe("reconnect", () => {
  test("a link that worked and dropped is retried with growing delays", () => {
    const t = setup();
    t.r.demand(false);
    expect(t.connects.length).toBe(1);
    for (let i = 0; i < DELAYS.length + 2; i += 1) {
      t.drop();
      t.r.linkEnded({ answered: true, offline: false, missing: false });
      const want = DELAYS[Math.min(i, DELAYS.length - 1)]!;
      expect(t.scheduled.at(-1)).toBe(t.now + want);
      t.r.fire();
    }
    expect(t.connects.length).toBe(DELAYS.length + 3);
  });

  test("an answer cancels the pending retry, and a link that then stays up starts the delays over", () => {
    const t = setup();
    t.r.linkEnded({ answered: true, offline: false, missing: false });
    t.r.linkEnded({ answered: true, offline: false, missing: false });
    expect(t.r.state.attempt).toBe(2);
    t.r.answered();
    expect(t.r.state).toEqual({ attempt: 2, retryAt: 0, auto: false });
    expect(t.scheduled.at(-1)).toBeNull();
    t.advance(STABLE_MS);
    t.drop();
    t.r.linkEnded({ answered: true, offline: false, missing: false });
    expect(t.scheduled.at(-1)).toBe(t.now + DELAYS[0]!);
  });

  test("an app that answers and drops again at once backs off instead of restarting every second", () => {
    const t = setup();
    t.r.demand(true);
    const waits: number[] = [];
    for (let i = 0; i < 6; i += 1) {
      t.r.answered();
      t.advance(200);
      t.drop();
      t.r.linkEnded({ answered: true, offline: false, missing: false });
      waits.push(t.scheduled.at(-1)! - t.now);
      t.advance(waits.at(-1)!);
      t.r.fire();
    }
    expect(waits).toEqual(DELAYS.slice(0, 6));
  });

  test("offline waits for demand, and pages may only ask once a minute", () => {
    const t = setup();
    t.r.linkEnded({ answered: false, offline: true, missing: false });
    expect(t.scheduled.at(-1)).toBeNull();
    t.r.fire();
    t.r.demand(false);
    expect(t.connects.length).toBe(0);
    t.r.demand(true);
    expect(t.connects.length).toBe(1);
    t.drop();
    t.r.linkEnded({ answered: false, offline: true, missing: false });
    t.advance(OFFLINE_WAIT);
    t.r.demand(false);
    expect(t.connects.length).toBe(2);
  });

  test("a missing host is only tried again after five minutes or a click", () => {
    const t = setup();
    t.r.linkEnded({ answered: false, offline: false, missing: true });
    t.advance(MISSING_WAIT - 1);
    t.r.demand(false);
    expect(t.connects.length).toBe(0);
    t.advance(1);
    t.r.demand(false);
    expect(t.connects.length).toBe(1);
  });

  test("a restarted worker picks up a pending retry", () => {
    const t = setup();
    t.r.restore({ attempt: 3, retryAt: t.now + 5000, auto: true });
    expect(t.scheduled.at(-1)).toBe(t.now + 5000);
    expect(t.connects.length).toBe(0);
    const late = setup();
    late.r.restore({ attempt: 3, retryAt: late.now - 1, auto: true });
    expect(late.connects.length).toBe(1);
  });

  test("never connects twice", () => {
    const t = setup();
    t.r.demand(true);
    t.r.demand(true);
    t.r.fire();
    expect(t.connects.length).toBe(1);
  });
});

describe("after the owner quits the app", () => {
  const quitEnd = { answered: true, offline: false, missing: false, quit: true };

  test("nothing but a click connects, and the click starts over", () => {
    const t = setup();
    t.r.demand(false);
    t.drop();
    t.r.linkEnded(quitEnd);
    expect(t.r.state).toEqual({ attempt: 0, retryAt: 0, auto: false, quit: true });
    expect(t.scheduled.at(-1)).toBeNull();
    t.advance(DELAYS.at(-1)! * 2);
    t.r.demand(false);
    t.r.fire();
    expect(t.connects.length).toBe(1);
    t.r.demand(true);
    expect(t.connects.length).toBe(2);
    expect(t.r.state.quit).toBeUndefined();
  });

  test("a link that ends while quit stays quit, and a woken worker does not connect", () => {
    const t = setup();
    t.r.linkEnded(quitEnd);
    t.r.linkEnded({ answered: false, offline: false, missing: false });
    expect(t.r.state.quit).toBe(true);
    const woken = setup();
    woken.r.restore({ attempt: 2, retryAt: 0, auto: true, quit: true });
    woken.r.demand(false);
    expect(woken.connects.length).toBe(0);
    expect(t.persisted.at(-1)?.quit).toBe(true);
  });
});
