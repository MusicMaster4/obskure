/**
 * The small menu under a field, in the top layer. Its size depends only on
 * its kind, never on what it shows, so page scripts probing the box learn
 * nothing about logins or addresses.
 *
 * A menu we open by ourselves, the strong password offered while someone
 * signs up, is smaller, never takes the focus and keeps clear of the field
 * being typed in.
 */
import type { Address, MenuItem, MenuKind, MenuReply } from "../../shared/messages";
import { el, keyIcon, moonCanvas, setText } from "./art";
import { Guard } from "./guard";
import type { Host } from "./host";

export type PanelKind = MenuKind | "email";

const WIDTH = 296;
const HEIGHT = 218;
/** New-password fields only ever show one row, so a shorter menu tells the page nothing. */
const SHORT = 134;
/** The offer we open by ourselves: one row. */
const OFFER = 58;
const GAP = 6;
const EDGE = 8;

export interface MenuActions {
  load(kind: MenuKind): Promise<MenuReply | null>;
  pick(item: MenuItem, kind: MenuKind): void;
  generate(): void;
  pickAddress(a: Address): void;
  openApp(): void;
}

export interface OpenOptions {
  /** Opened from the keyboard: focus goes to the first row. */
  keyboard?: boolean;
  /** Opened by us, not by the person: small, no focus, out of the way. */
  auto?: boolean;
  /** Already loaded, so there is no loading state. */
  reply?: MenuReply;
  /** The email kind's rows. */
  addresses?: Address[];
  /** Under "Strong password": the address typed, or the length. */
  sub?: string;
  /** Never drawn over this, the field being typed in. */
  avoid?: Element | null;
}

const overlaps = (a: { left: number; top: number; right: number; bottom: number }, b: DOMRect) =>
  a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;

export class Menu {
  readonly panel: HTMLDivElement;
  private readonly guard: Guard;
  private anchor: HTMLInputElement | null = null;
  private kind: PanelKind = "login";
  private o: OpenOptions = {};
  private returnTo: HTMLElement | null = null;
  private runs = new Map<HTMLElement, () => void>();
  private last: { x: number; y: number } | null = null;
  private raf = 0;
  private token = 0;
  private phaseReady = false;

  constructor(
    private readonly host: Host,
    private readonly actions: MenuActions,
  ) {
    this.panel = el("div", "menu");
    this.panel.setAttribute("popover", "manual");
    this.panel.setAttribute("role", "dialog");
    this.panel.setAttribute("aria-label", "Obskure");
    host.root.append(this.panel);
    this.guard = new Guard(host);
    host.onMove(() => this.close(false));
    // Keep focus in the page field while the mouse is used.
    this.panel.addEventListener("pointerdown", (e) => {
      if (!(e.target instanceof HTMLButtonElement)) e.preventDefault();
    });
    this.panel.addEventListener("keydown", (e) => this.onKey(e));
    this.panel.addEventListener("focusout", (e) => {
      const to = e.relatedTarget as Node | null;
      if (to && (this.panel.contains(to) || to === this.anchor)) return;
      queueMicrotask(() => {
        if (!this.panel.contains(this.host.root.activeElement) && document.activeElement !== this.anchor) this.close(false);
      });
    });
  }

  get isOpen(): boolean {
    return this.anchor !== null;
  }

  get field(): HTMLInputElement | null {
    return this.anchor;
  }

  get openKind(): PanelKind | null {
    return this.anchor ? this.kind : null;
  }

  /** Opened by us rather than asked for. */
  get isAuto(): boolean {
    return this.anchor !== null && this.o.auto === true;
  }

  async open(anchor: HTMLInputElement, kind: PanelKind, o: OpenOptions = {}): Promise<void> {
    if (this.anchor === anchor && this.kind === kind && !!this.o.auto === !!o.auto) {
      if (o.keyboard) this.focusFirst();
      return;
    }
    this.close(false);
    this.host.ensure();
    this.anchor = anchor;
    this.kind = kind;
    this.o = o;
    this.panel.classList.toggle("short", kind === "new" && !o.auto);
    this.panel.classList.toggle("offer", kind === "new" && !!o.auto);
    const token = ++this.token;
    if (o.reply || kind === "email") this.render(o.reply ?? { state: "ready", host: "", items: [] });
    else this.renderLoading();
    this.panel.showPopover();
    if (!this.place(true)) return;
    this.guard.watch(this.panel);
    this.follow();
    if (o.reply || kind === "email") {
      if (o.keyboard) this.focusFirst();
      return;
    }
    const reply = await this.actions.load(kind);
    if (token !== this.token || !this.anchor) return;
    this.render(reply);
    if (o.keyboard) this.focusFirst();
  }

  /** The connection changed under a menu the person opened: what it shows is asked for again. */
  async reload(): Promise<void> {
    if (!this.anchor || this.o.reply || this.kind === "email") return;
    const kind = this.kind;
    const token = ++this.token;
    this.renderLoading();
    const reply = await this.actions.load(kind);
    if (token !== this.token || !this.anchor) return;
    this.render(reply);
    // New rows under a resting pointer: a click needs a fresh move over them.
    this.guard.moved();
  }

  close(refocus: boolean): void {
    if (!this.anchor) return;
    const back = this.returnTo && this.returnTo.isConnected ? this.returnTo : this.anchor;
    this.anchor = null;
    this.returnTo = null;
    this.token += 1;
    cancelAnimationFrame(this.raf);
    this.guard.unwatch();
    this.runs.clear();
    this.last = null;
    if (this.panel.matches(":popover-open")) this.panel.hidePopover();
    this.panel.replaceChildren();
    if (refocus && back.isConnected) back.focus({ preventScroll: true });
  }

  /** Moves the keyboard into the menu, remembering where it came from. */
  focusFirst(): void {
    const active = document.activeElement;
    if (!this.returnTo && active instanceof HTMLElement && active !== this.host.el) this.returnTo = active;
    this.focusRow(0);
  }

  /** Close when the anchor disappears or scrolls away; otherwise keep the menu under it. */
  private follow() {
    const tick = () => {
      if (!this.anchor) return;
      if (!this.anchor.isConnected) return this.close(false);
      if (!this.place(false)) return;
      this.raf = requestAnimationFrame(tick);
    };
    this.raf = requestAnimationFrame(tick);
  }

  private height(): number {
    if (this.kind === "new") return this.o.auto ? OFFER : SHORT;
    return HEIGHT;
  }

  /** Under the anchor, or above it when there is no room or that would cover the field being typed in. False when it had to close. */
  private place(first: boolean): boolean {
    const a = this.anchor;
    if (!a) return false;
    const r = a.getBoundingClientRect();
    if (r.bottom < 0 || r.top > innerHeight || r.width === 0) {
      this.close(false);
      return false;
    }
    const h = this.height();
    let x = r.width >= WIDTH ? r.left : r.right - WIDTH;
    x = Math.round(Math.min(Math.max(EDGE, x), innerWidth - WIDTH - EDGE));
    const avoid = this.o.avoid && this.o.avoid !== a && this.o.avoid.isConnected ? this.o.avoid.getBoundingClientRect() : null;
    const below = r.bottom + GAP;
    const above = r.top - GAP - h;
    const fits = (y: number) => y >= EDGE && y + h <= innerHeight - EDGE && !(avoid && overlaps({ left: x, right: x + WIDTH, top: y, bottom: y + h }, avoid));
    let y: number;
    if (fits(below)) y = below;
    else if (fits(above)) y = above;
    else if (this.o.auto) {
      // Nowhere out of the way: offered again when the field is focused.
      this.close(false);
      return false;
    } else y = below + h > innerHeight - EDGE && above >= EDGE ? above : below;
    y = Math.round(Math.max(EDGE, Math.min(y, innerHeight - h - EDGE)));
    if (this.last && Math.abs(this.last.x - x) < 0.5 && Math.abs(this.last.y - y) < 0.5) return true;
    this.last = { x, y };
    this.panel.style.left = `${x}px`;
    this.panel.style.top = `${y}px`;
    if (!first) this.guard.moved();
    return true;
  }

  private head(host: string) {
    const head = el("div", "head");
    head.append(moonCanvas(12, this.phaseReady ? 1 : 0, this.host.colors(), this.host.colors().lift), el("span", "site", host));
    return head;
  }

  private renderLoading() {
    const body = el("div", "body");
    for (let i = 0; i < 3; i += 1) {
      const s = el("div", "skeleton");
      const g = el("i", "g");
      const t = el("i");
      t.style.width = `${120 - i * 22}px`;
      s.append(g, t);
      body.append(s);
    }
    this.panel.replaceChildren(this.head(""), body, el("div", "foot"));
  }

  private render(reply: MenuReply | null) {
    this.phaseReady = reply?.state === "ready";
    const host = reply?.host ?? "";
    const body = el("div", "body");
    body.setAttribute("role", "listbox");
    const foot = el("div", "foot");
    this.runs.clear();

    if (this.kind === "email") {
      body.classList.add("addresses");
      for (const a of this.o.addresses ?? []) {
        this.addRow(body, { glyph: letterOf(a.address), title: a.address, sub: a.default ? "Default" : "", run: () => this.actions.pickAddress(a) });
      }
      this.panel.replaceChildren(this.head(host), body);
      return;
    }
    if (!reply || reply.state !== "ready") {
      body.removeAttribute("role");
      body.append(this.note(reply?.state ?? "offline"));
    } else if (this.kind === "new") {
      this.addRow(body, { glyph: keyIcon(), title: "Strong password", sub: this.o.sub ?? "", run: () => this.actions.generate() });
      if (this.o.auto) {
        this.panel.replaceChildren(body);
        return;
      }
    } else {
      // New-password fields get a fresh password only; saved logins belong to the login field.
      const items = reply.items;
      for (const item of items) {
        this.addRow(body, {
          glyph: letterOf(item.title || host),
          title: item.title || host,
          sub: item.username || "No username",
          run: () => this.actions.pick(item, this.kind as MenuKind),
        });
      }
      if (items.length === 0) {
        body.removeAttribute("role");
        const n = el("div", "note");
        const p = el("p");
        p.append(el("strong", "", this.kind === "otp" ? "No codes here" : "No logins here"), el("span", "", host));
        n.append(p);
        body.append(n);
      }
    }
    if (reply?.state === "ready") {
      const open = el("button", "btn quiet", "Open Obskure");
      open.type = "button";
      this.guarded(open, () => this.actions.openApp());
      foot.append(open);
    }
    this.panel.replaceChildren(this.head(host), body, foot);
  }

  private note(state: string): HTMLElement {
    const n = el("div", "note");
    const p = el("p");
    let action: { label: string; run: () => void } | null = null;
    switch (state) {
      case "locked":
        p.append(el("strong", "", "Locked"), el("span", "", "Unlock Obskure to fill."));
        action = { label: "Unlock", run: () => this.actions.openApp() };
        break;
      case "unpaired":
      case "pairing":
        p.append(el("strong", "", "Not connected"), el("span", "", "Connect from the Obskure button in the toolbar."));
        break;
      case "missing":
        p.append(el("strong", "", "App not found"), el("span", "", "Install Obskure on this computer."));
        break;
      default:
        p.append(el("strong", "", "Not running"), el("span", "", "Start Obskure to fill."));
        action = { label: "Open Obskure", run: () => this.actions.openApp() };
    }
    n.append(moonCanvas(22, 0, this.host.colors(), this.host.colors().lift), p);
    if (action) {
      const b = el("button", "btn primary", action.label);
      b.type = "button";
      this.guarded(b, action.run);
      n.append(b);
    }
    return n;
  }

  private addRow(body: HTMLElement, r: { glyph: string | SVGSVGElement; title: string; sub: string; run: () => void }) {
    const row = el("div", "row");
    row.setAttribute("role", "option");
    row.tabIndex = -1;
    const glyph = el("span", typeof r.glyph === "string" ? "glyph" : "glyph key");
    if (typeof r.glyph === "string") setText(glyph, r.glyph);
    else glyph.append(r.glyph);
    const text = el("span", "text");
    text.append(el("span", "title", r.title));
    if (r.sub) text.append(el("span", "sub", r.sub));
    row.append(glyph, text);
    this.guarded(row, r.run);
    body.append(row);
  }

  /** Every control acts only when the guard agrees the user could see it. */
  private guarded(node: HTMLElement, run: () => void) {
    this.runs.set(node, run);
    node.addEventListener("pointermove", (e) => this.guard.pointerOver(node, e));
    node.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (this.guard.allowPointer(e, node)) run();
    });
  }

  private focusRow(i: number) {
    const targets = this.focusables();
    if (!targets.length) return;
    const n = (i + targets.length) % targets.length;
    targets.forEach((t, k) => t.classList.toggle("on", k === n));
    targets[n]!.focus({ preventScroll: false });
  }

  private focusables(): HTMLElement[] {
    return [...this.panel.querySelectorAll<HTMLElement>(".row, .btn")];
  }

  private onKey(e: KeyboardEvent) {
    if (!e.isTrusted) return;
    const targets = this.focusables();
    const current = targets.indexOf(this.host.root.activeElement as HTMLElement);
    switch (e.key) {
      case "ArrowDown":
        this.focusRow(current + 1);
        break;
      case "ArrowUp":
        this.focusRow(current <= 0 ? targets.length - 1 : current - 1);
        break;
      case "Home":
        this.focusRow(0);
        break;
      case "End":
        this.focusRow(targets.length - 1);
        break;
      case "Escape":
      case "Tab":
        this.close(true);
        break;
      case "Enter":
      case " ": {
        const target = targets[current];
        if (!target) return;
        if (this.guard.allowKey(e, target)) this.runs.get(target)?.();
        break;
      }
      default:
        return;
    }
    e.preventDefault();
    e.stopPropagation();
  }
}

function letterOf(title: string): string {
  return title.trim().match(/\p{L}|\p{N}/u)?.[0]?.toUpperCase() ?? "?";
}
