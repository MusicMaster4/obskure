/**
 * When to open the native link again. Every connection starts the app if it
 * is not running, so retries only happen after a link that worked drops
 * (an update, a restart). The delays grow until a link stays up for a
 * minute, so an app that answers and then falls over is not restarted every
 * second. After "offline" or a missing host we wait for demand: the popup
 * always tries, a page with a login form at most once a minute.
 *
 * When the owner quits the app, nothing but a click of theirs connects
 * again, since every connection would start it. That lasts until the browser
 * restarts: the state lives in session storage.
 *
 * The state is small and persisted, so a suspended service worker picks up
 * where it left off when an alarm or a message wakes it.
 */
import type { LinkEnd } from "./client";

export const DELAYS = [1, 2, 5, 10, 30, 60, 120, 300].map((s) => s * 1000);
export const OFFLINE_WAIT = 60_000;
export const MISSING_WAIT = 300_000;
/** A link that stayed up this long has earned a fresh start on the delays. */
export const STABLE_MS = 60_000;

export interface RetryState {
  attempt: number;
  /** Epoch ms. Before this, only a forced demand connects. */
  retryAt: number;
  /** A retry is scheduled for `retryAt`. */
  auto: boolean;
  /** The owner quit the app: only a forced demand connects. */
  quit?: boolean;
}

export interface ReconnectOptions {
  connect(): void;
  connected(): boolean;
  /** Arms a single wake-up, or clears it with null. */
  schedule(at: number | null): void;
  persist(s: RetryState): void;
  now(): number;
}

export class Reconnect {
  private s: RetryState = { attempt: 0, retryAt: 0, auto: false };
  /** When the current link first answered. */
  private upSince: number | null = null;

  constructor(private readonly o: ReconnectOptions) {}

  get state(): RetryState {
    return { ...this.s };
  }

  /** After a worker restart. */
  restore(s: RetryState): void {
    this.s = { ...s };
    if (s.quit || !s.auto || this.o.connected()) return;
    if (s.retryAt <= this.o.now()) this.fire();
    else this.o.schedule(s.retryAt);
  }

  answered(): void {
    this.upSince ??= this.o.now();
    if (this.s.quit) return;
    if (!this.s.auto && this.s.retryAt === 0) return;
    this.update({ attempt: this.s.attempt, retryAt: 0, auto: false });
    this.o.schedule(null);
  }

  linkEnded(end: LinkEnd): void {
    const now = this.o.now();
    if (end.quit || this.s.quit) {
      this.upSince = null;
      this.update({ attempt: 0, retryAt: 0, auto: false, quit: true });
      this.o.schedule(null);
      return;
    }
    const stable = this.upSince !== null && now - this.upSince >= STABLE_MS;
    this.upSince = null;
    if (end.missing) {
      this.update({ attempt: 0, retryAt: now + MISSING_WAIT, auto: false });
      this.o.schedule(null);
      return;
    }
    if (end.offline) {
      this.update({ attempt: 0, retryAt: now + OFFLINE_WAIT, auto: false });
      this.o.schedule(null);
      return;
    }
    const attempt = stable ? 0 : this.s.attempt;
    const delay = DELAYS[Math.min(attempt, DELAYS.length - 1)]!;
    this.update({ attempt: attempt + 1, retryAt: now + delay, auto: true });
    this.o.schedule(now + delay);
  }

  /** Something wants the app. `force` for a click in the extension. */
  demand(force: boolean): void {
    if (this.s.quit) {
      if (!force) return;
      this.update({ attempt: 0, retryAt: 0, auto: false });
    }
    if (this.o.connected()) return;
    if (!force && this.o.now() < this.s.retryAt) return;
    this.o.connect();
  }

  /** The timer or alarm went off. */
  fire(): void {
    if (this.s.quit || !this.s.auto || this.o.connected()) return;
    this.o.connect();
  }

  private update(next: RetryState) {
    this.s = next;
    this.o.persist({ ...next });
  }
}
