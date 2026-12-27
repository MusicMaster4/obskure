/** Offer to save or update, top right of the page, in the top layer. It never takes focus by itself. */
import { el, moonCanvas, setText } from "./art";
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
  dismiss(): void;
}

export class Bar {
  readonly panel: HTMLDivElement;
  private readonly guard: Guard;
  private runs = new Map<HTMLElement, () => void>();
  private busy = false;
  private shownFor: BarOffer | null = null;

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
    // Moving the host closed the popover; the offer still stands.
    host.onMove(() => {
      if (this.shownFor && !this.isOpen) this.open();
    });
    this.panel.addEventListener("keydown", (e) => {
      if (!e.isTrusted) return;
      const target = this.host.root.activeElement as HTMLElement | null;
      if (e.key === "Escape") {
        this.actions.dismiss();
        this.hide();
      } else if ((e.key === "Enter" || e.key === " ") && target && this.runs.has(target)) {
        if (this.guard.allowKey(e, target)) this.runs.get(target)!();
      } else {
        return;
      }
      e.preventDefault();
      e.stopPropagation();
    });
    window.addEventListener("resize", () => this.isOpen && this.place(), { passive: true });
  }

  get isOpen(): boolean {
    return this.panel.matches(":popover-open");
  }

  show(offer: BarOffer): void {
    this.host.ensure();
    const text = el("div", "text");
    const what = offer.action === "update" ? "Update password?" : "Save login?";
    // The bar sits on the site it is about, so the username says enough; the site only when there is none.
    const who = offer.action === "update" ? [offer.title, offer.username].filter(Boolean).join(" \u00b7 ") : offer.username || offer.host;
    const sub = el("span", "sub", who);
    text.append(el("span", "title", what), sub);
    const actions = el("div", "actions");
    const later = this.button("Not now", "quiet", () => {
      this.actions.dismiss();
      this.hide();
    });
    const save = this.button(offer.action === "update" ? "Update" : "Save", "primary", () => {
      if (this.busy) return;
      this.busy = true;
      void this.actions.save().then((ok) => {
        this.busy = false;
        if (ok) return this.hide();
        setText(sub, "Could not save. Try again from the app.");
        sub.classList.add("error");
      });
    });
    actions.append(later, save);
    const c = this.host.colors();
    this.panel.replaceChildren(moonCanvas(22, 1, c, c.lift), text, actions);
    this.shownFor = offer;
    this.open();
  }

  private open() {
    if (!this.isOpen) this.panel.showPopover();
    this.place();
    this.guard.watch(this.panel);
  }

  hide(): void {
    this.shownFor = null;
    this.guard.unwatch();
    this.runs.clear();
    if (this.isOpen) this.panel.hidePopover();
    this.panel.replaceChildren();
  }

  private place() {
    const width = Math.min(372, innerWidth - 24);
    this.panel.style.width = `${width}px`;
    this.panel.style.left = `${Math.max(12, innerWidth - width - 16)}px`;
    this.panel.style.top = "16px";
    this.guard.moved();
  }

  private button(label: string, tone: "primary" | "quiet", run: () => void): HTMLButtonElement {
    const b = el("button", `btn ${tone}`, label);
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
