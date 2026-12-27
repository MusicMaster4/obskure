/**
 * Decides whether a click or key press on our menu or bar really came from
 * a user who could see it. Against the DOM-based clickjacking published in
 * 2025: our UI made transparent, covered by a decoy (even one with
 * pointer-events: none), or moved under the pointer just before the click.
 *
 *  - Only trusted events.
 *  - The page has not touched our host for a while.
 *  - IntersectionObserver v2 must report the panel visible: no opacity,
 *    filter or transform on it or any ancestor or frame, and nothing drawn
 *    over it. It must have stayed that way for a while.
 *  - The panel must not have moved recently, and the pointer must have moved
 *    over the target after the panel settled.
 *  - At the moment of the click: our styles intact, drawn at real size
 *    (no CSS zoom), the hit test lands on the target, and the page has
 *    focus. A frame zoomed by its parent is caught by the worker.
 */
import { styleVisible, zoomOf } from "../visible";
import type { Host } from "./host";

export const SETTLE_MS = 450;

export interface GuardClock {
  now(): number;
}

const supportsV2 = typeof IntersectionObserverEntry !== "undefined" && "isVisible" in IntersectionObserverEntry.prototype;

export class Guard {
  private io: IntersectionObserver | null = null;
  private visible = false;
  private visibleSince = 0;
  private movedAt = 0;
  private hovered = new WeakMap<Element, number>();

  private readonly host: HTMLElement;
  private readonly root: ShadowRoot;

  constructor(
    private readonly ui: Host,
    private readonly clock: GuardClock = { now: () => performance.now() },
  ) {
    this.host = ui.el;
    this.root = ui.root;
  }

  /** Starts watching a panel that was just shown. */
  watch(panel: HTMLElement): void {
    this.unwatch();
    this.visible = false;
    this.visibleSince = 0;
    this.movedAt = this.clock.now();
    if (!supportsV2) return;
    const init = { threshold: [1], trackVisibility: true, delay: 100 } as IntersectionObserverInit;
    this.io = new IntersectionObserver((entries) => {
      const e = entries[entries.length - 1] as IntersectionObserverEntry & { isVisible?: boolean };
      const now = e.isVisible === true && e.intersectionRatio >= 0.99;
      if (now && !this.visible) this.visibleSince = this.clock.now();
      this.visible = now;
    }, init);
    this.io.observe(panel);
  }

  unwatch(): void {
    this.io?.disconnect();
    this.io = null;
    this.visible = false;
  }

  /** We repositioned the panel: it has to settle again. */
  moved(): void {
    this.movedAt = this.clock.now();
    this.hovered = new WeakMap();
  }

  /** Call from trusted pointermove over a target. */
  pointerOver(target: Element, e: PointerEvent): void {
    if (!e.isTrusted) return;
    const now = this.clock.now();
    if (now - this.movedAt >= SETTLE_MS) this.hovered.set(target, now);
  }

  private settled(): boolean {
    const now = this.clock.now();
    // A page that keeps fading our host loses every time, but a click right after we undid it must not count.
    const untouched = now - this.ui.tamperedAt >= SETTLE_MS;
    return this.visible && untouched && now - this.visibleSince >= SETTLE_MS && now - this.movedAt >= SETTLE_MS;
  }

  private intact(target: Element): boolean {
    const cs = getComputedStyle(this.host);
    if (cs.opacity !== "1" || cs.visibility !== "visible" || cs.filter !== "none" || cs.transform !== "none") return false;
    if (cs.display === "none" || cs.mixBlendMode !== "normal" || cs.clipPath !== "none") return false;
    // The host cancels page zoom; anything left over means our UI is not drawn at its real size.
    if (Math.abs(zoomOf(this.host) - 1) > 0.01) return false;
    return target.isConnected && styleVisible(target);
  }

  allowPointer(e: MouseEvent, target: Element): boolean {
    if (!e.isTrusted || !document.hasFocus()) return false;
    if (!this.settled() || !this.intact(target)) return false;
    const seen = this.hovered.get(target);
    if (seen === undefined || seen < this.movedAt) return false;
    const r = target.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) return false;
    if (document.elementFromPoint(e.clientX, e.clientY) !== this.host) return false;
    const hit = this.root.elementFromPoint(e.clientX, e.clientY);
    return hit !== null && (hit === target || target.contains(hit));
  }

  allowKey(e: KeyboardEvent, target: Element): boolean {
    if (!e.isTrusted || !document.hasFocus()) return false;
    if (!this.settled() || !this.intact(target)) return false;
    return this.root.activeElement === target || target.contains(this.root.activeElement);
  }
}
