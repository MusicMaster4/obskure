/**
 * The bar in the top right corner, in the top layer. One at a time: it asks
 * to save or update, says "Saved" with "Undo", or offers the default email on
 * a signup page. It never takes focus by itself, and its size depends only on
 * which of these it is, never on what it shows.
 */
import { closeIcon, el, keysOf, moonCanvas, setText } from "./art";
import { Guard } from "./guard";
import type { Host } from "./host";

export interface BarOffer {
  action: "save" | "update";
  host: string;
  username: string;
  title: string;
}

export interface BarActions {
  save(): Promise<boolean>;
  undo(): Promise<boolean>;
  dismiss(): void;
  /** The default email bar: fill the form. */
  use(): void;
  /** The default email bar was closed with its button. */
  close(): void;
}

export type BarKind = "ask" | "saved" | "signup";

const WIDTH = 372;
const SIGNUP_WIDTH = 404;

export class Bar {
  readonly panel: HTMLDivElement;
  private readonly guard: Guard;
  private runs = new Map<HTMLElement, () => void>();
  private busy = false;
  private shown: BarKind | null = null;
  private timer = 0;
  private left = 0;
  private since = 0;
  private hovered = false;

  constructor(
    private readonly host: Host,
    private readonly actions: BarActions,
  ) {
    this.panel = el("div", "bar");
    this.panel.setAttribute("popover", "manual");
    this.panel.setAttribute("role", "dialog");
    this.panel.setAttribute("aria-label", "Obskure");
    host.root.append(this.panel);
    this.guard = new Guard(host);
    // Moving the host closed the popover; the bar still stands.
    host.onMove(() => {
      if (this.shown && !this.isOpen) this.open();
    });
    this.panel.addEventListener("keydown", (e) => {
      if (!e.isTrusted) return;
      const target = this.host.root.activeElement as HTMLElement | null;
      if (e.key === "Escape") {
        this.escape();
      } else if ((e.key === "Enter" || e.key === " ") && target && this.runs.has(target)) {
        if (this.guard.allowKey(e, target)) this.runs.get(target)!();
      } else {
        return;
      }
      e.preventDefault();
      e.stopPropagation();
    });
    // "Saved" waits while the pointer rests on it.
    this.panel.addEventListener("pointerenter", () => {
      this.hovered = true;
      this.pause();
    });
    this.panel.addEventListener("pointerleave", () => {
      this.hovered = false;
      if (this.shown === "saved") this.resume(Math.max(this.left, 2500));
    });
    window.addEventListener("resize", () => this.isOpen && this.place(), { passive: true });
  }

  get isOpen(): boolean {
    return this.panel.matches(":popover-open");
  }

  get kind(): BarKind | null {
    return this.shown;
  }

  /** "Save login?" or "Update password?" */
  ask(offer: BarOffer): void {
    this.reset();
    const what = offer.action === "update" ? "Update password?" : "Save login?";
    // The bar sits on the site it is about, so the username says enough; the site only when there is none.
    const who = offer.action === "update" ? [offer.title, offer.username].filter(Boolean).join(" \u00b7 ") : offer.username || offer.host;
    const { text, sub } = this.text(what, who);
    const later = this.button("Not now", "quiet", () => this.escape());
    const save = this.button(offer.action === "update" ? "Update" : "Save", "primary", () => {
      if (this.busy) return;
      this.busy = true;
      void this.actions.save().then((ok) => {
        this.busy = false;
        if (ok) return this.hide();
        this.error(sub, "Could not save. Try again from the app.");
      });
    });
    this.fill("ask", text, [later, save]);
  }

  /** Saved without asking. Undo for as long as it shows. */
  saved(offer: BarOffer, ms: number): void {
    this.reset();
    const { text, sub } = this.text("Saved", offer.username || offer.host);
    const undo = this.button("Undo", "quiet", () => {
      if (this.busy) return;
      this.busy = true;
      this.pause();
      void this.actions.undo().then((ok) => {
        this.busy = false;
        if (ok) return this.hide();
        this.error(sub, "Could not undo. Open Obskure to remove it.");
        this.resume(4000);
      });
    });
    this.fill("saved", text, [undo]);
    this.resume(ms);
  }

  /** The default email on a signup form. `keys` is the shortcut as Chrome has it, "" when there is none. */
  signup(email: string, keys: string): void {
    this.reset();
    const text = el("div", "text");
    text.append(el("span", "title", email));
    if (keys) text.append(keysOf(keys));
    const use = this.button("Use default email", "primary", () => this.actions.use());
    const close = this.button("", "icon", () => {
      this.actions.close();
      this.hide();
    });
    close.setAttribute("aria-label", "Close");
    close.title = "Close";
    close.append(closeIcon());
    this.fill("signup", text, [use, close]);
  }

  hide(): void {
    this.reset();
    this.shown = null;
    this.guard.unwatch();
    if (this.isOpen) this.panel.hidePopover();
    this.panel.replaceChildren();
  }

  private reset() {
    this.pause();
    this.runs.clear();
    this.busy = false;
  }

  /** Esc, or Not now: the offer is declined. */
  escape(): void {
    if (this.shown === "ask" || this.shown === "saved") this.actions.dismiss();
    this.hide();
  }

  private text(title: string, subText: string) {
    const text = el("div", "text");
    const sub = el("span", "sub", subText);
    text.append(el("span", "title", title), sub);
    return { text, sub };
  }

  private error(sub: HTMLElement, message: string) {
    setText(sub, message);
    sub.classList.add("error");
  }

  private fill(kind: BarKind, text: HTMLElement, buttons: HTMLButtonElement[]) {
    this.host.ensure();
    const actions = el("div", "actions");
    actions.append(...buttons);
    const c = this.host.colors();
    this.panel.replaceChildren(moonCanvas(22, 1, c, c.lift), text, actions);
    this.panel.classList.toggle("wide", kind === "signup");
    this.shown = kind;
    this.open();
  }

  private open() {
    if (!this.isOpen) this.panel.showPopover();
    this.place();
    this.guard.watch(this.panel);
  }

  private resume(ms: number) {
    this.pause();
    this.left = ms;
    this.since = performance.now();
    if (this.hovered) return;
    this.timer = window.setTimeout(() => this.hide(), ms);
  }

  private pause() {
    if (!this.timer) return;
    clearTimeout(this.timer);
    this.timer = 0;
    this.left = Math.max(0, this.left - (performance.now() - this.since));
  }

  private place() {
    const width = Math.min(this.shown === "signup" ? SIGNUP_WIDTH : WIDTH, innerWidth - 24);
    this.panel.style.width = `${width}px`;
    this.panel.style.left = `${Math.max(12, innerWidth - width - 16)}px`;
    this.panel.style.top = "16px";
    this.guard.moved();
  }

  private button(label: string, tone: "primary" | "quiet" | "icon", run: () => void): HTMLButtonElement {
    const b = el("button", `btn ${tone}`, label || undefined);
    b.type = "button";
    this.runs.set(b, run);
    b.addEventListener("pointermove", (e) => this.guard.pointerOver(b, e));
    b.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (this.guard.allowPointer(e, b)) run();
    });
    return b;
  }
}
