/**
 * The small menu under a field, in the top layer. Its size never depends on
 * what it shows, so page scripts probing the box learn nothing about logins.
 */
import type { MenuItem, MenuKind, MenuReply } from "../../shared/messages";
import { el, keyIcon, moonCanvas } from "./art";
import { Guard } from "./guard";
import type { Host } from "./host";

const WIDTH = 296;
const HEIGHT = 218;
/** New-password fields only ever show one row, so a shorter menu tells the page nothing. */
const SHORT = 134;
const GAP = 6;
const EDGE = 8;

export interface MenuActions {
  load(kind: MenuKind): Promise<MenuReply | null>;
  pick(item: MenuItem, kind: MenuKind): void;
  generate(): void;
  openApp(): void;
}

export class Menu {
  readonly panel: HTMLDivElement;
  private readonly guard: Guard;
  private anchor: HTMLInputElement | null = null;
  private kind: MenuKind = "login";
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
    this.guard = new Guard(host.el, host.root);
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

  setReady(ready: boolean): void {
    this.phaseReady = ready;
  }

  async open(anchor: HTMLInputElement, kind: MenuKind, viaKeyboard: boolean): Promise<void> {
    if (this.anchor === anchor && this.kind === kind) {
      if (viaKeyboard) this.focusRow(0);
      return;
    }
    this.close(false);
    this.host.ensure();
    this.anchor = anchor;
    this.kind = kind;
    this.panel.classList.toggle("short", kind === "new");
    const token = ++this.token;
    this.renderLoading();
    this.panel.showPopover();
    this.place(true);
    this.guard.watch(this.panel);
    this.follow();
    const reply = await this.actions.load(kind);
    if (token !== this.token || !this.anchor) return;
    this.render(reply);
    if (viaKeyboard) this.focusRow(0);
  }

  close(refocus: boolean): void {
    if (!this.anchor) return;
    const anchor = this.anchor;
    this.anchor = null;
    this.token += 1;
    cancelAnimationFrame(this.raf);
    this.guard.unwatch();
    this.runs.clear();
    this.last = null;
    if (this.panel.matches(":popover-open")) this.panel.hidePopover();
    this.panel.replaceChildren();
    if (refocus && anchor.isConnected) anchor.focus({ preventScroll: true });
  }

  /** Close when the anchor disappears or scrolls away; otherwise keep the menu under it. */
  private follow() {
    const tick = () => {
      if (!this.anchor) return;
      if (!this.anchor.isConnected) return this.close(false);
      this.place(false);
      this.raf = requestAnimationFrame(tick);
    };
    this.raf = requestAnimationFrame(tick);
  }

  private place(first: boolean) {
    const a = this.anchor;
    if (!a) return;
    const r = a.getBoundingClientRect();
    if (r.bottom < 0 || r.top > innerHeight || r.width === 0) return this.close(false);
    let x = r.width >= WIDTH ? r.left : r.right - WIDTH;
    x = Math.round(Math.min(Math.max(EDGE, x), innerWidth - WIDTH - EDGE));
    let y = r.bottom + GAP;
    const h = this.kind === "new" ? SHORT : HEIGHT;
    if (y + h > innerHeight - EDGE && r.top - GAP - h >= EDGE) y = r.top - GAP - h;
    y = Math.round(Math.max(EDGE, Math.min(y, innerHeight - h - EDGE)));
    if (this.last && Math.abs(this.last.x - x) < 0.5 && Math.abs(this.last.y - y) < 0.5) return;
    this.last = { x, y };
    this.panel.style.left = `${x}px`;
    this.panel.style.top = `${y}px`;
    if (!first) this.guard.moved();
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
    this.setReady(reply?.state === "ready");
    const host = reply?.host ?? "";
    const body = el("div", "body");
    body.setAttribute("role", "listbox");
    const foot = el("div", "foot");
    this.runs.clear();

    if (!reply || reply.state !== "ready") {
      body.removeAttribute("role");
      body.append(this.note(reply?.state ?? "offline"));
    } else {
      if (this.kind === "new") {
        this.addRow(body, { glyph: keyIcon(), title: "Strong password", sub: "Offered to save when you submit", run: () => this.actions.generate() });
      }
      // New-password fields get a fresh password only; saved logins belong to the login field.
      const items = this.kind === "new" ? [] : reply.items;
      for (const item of items) {
        this.addRow(body, {
          glyph: letterOf(item.title || host),
          title: item.title || host,
          sub: item.username || "No username",
          run: () => this.actions.pick(item, this.kind),
        });
      }
      if (this.kind !== "new" && items.length === 0) {
        body.removeAttribute("role");
        const n = el("div", "note");
        const p = el("p");
        p.append(el("strong", "", this.kind === "otp" ? "No codes here" : "No logins here"), document.createTextNode(host));
        n.append(p);
        body.append(n);
      }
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
        p.append(el("strong", "", "Locked"), document.createTextNode("Unlock Obskure to fill."));
        action = { label: "Unlock", run: () => this.actions.openApp() };
        break;
      case "unpaired":
      case "pairing":
        p.append(el("strong", "", "Not connected"), document.createTextNode("Connect from the Obskure button in the toolbar."));
        break;
      case "missing":
        p.append(el("strong", "", "App not found"), document.createTextNode("Install Obskure on this computer."));
        break;
      default:
        p.append(el("strong", "", "Not running"), document.createTextNode("Start Obskure to fill."));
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
    if (typeof r.glyph === "string") glyph.textContent = r.glyph;
    else glyph.append(r.glyph);
    const text = el("span", "text");
    text.append(el("span", "title", r.title), el("span", "sub", r.sub));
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
