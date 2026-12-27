/**
 * One element in the page holds all our UI in a closed shadow root. Page
 * scripts can see that it exists, never what is inside. Styles come from a
 * constructed sheet, which page CSP cannot block, and the page's own CSS
 * cannot reach in.
 *
 * The host is a plain div. A custom element name could be defined by the
 * page before we create it, and a custom element's closed shadow root is
 * open to its ElementInternals.
 */
import tokens from "@obskure/ui/tokens.css?raw";
import { zoomAbove } from "../visible";
import { CSS } from "./styles";

export interface Colors {
  light: string;
  shade: string;
  night: string;
  lift: string;
}

const HOST_STYLE: Array<[string, string]> = [
  ["all", "initial"],
  ["position", "fixed"],
  ["inset", "0"],
  ["width", "0"],
  ["height", "0"],
  ["overflow", "visible"],
  ["z-index", "2147483647"],
  ["pointer-events", "none"],
  ["display", "block"],
  ["opacity", "1"],
  ["visibility", "visible"],
  ["transform", "none"],
  ["filter", "none"],
  ["contain", "none"],
];

/** A modal dialog makes everything outside it inert, so our UI has to live inside the top one. */
function container(): Element {
  const modals = document.querySelectorAll("dialog:modal");
  return modals[modals.length - 1] ?? document.documentElement;
}

export class Host {
  readonly el: HTMLElement;
  readonly root: ShadowRoot;
  /** Moons live here, under page modals like any page content. */
  readonly layer: HTMLDivElement;
  private colorCache: Colors | null = null;
  private placed = false;
  private readonly moveFns: Array<() => void> = [];
  /** The style we last wrote, and the zoom it cancels. */
  private written = "";
  private zoom = "";
  private changedAt = -Infinity;
  private readonly watcher = new MutationObserver(() => this.restyle());

  constructor() {
    this.el = document.createElement("div");
    this.root = this.el.attachShadow({ mode: "closed" });
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(tokens.replace(/:root\b/g, ":host") + CSS);
    this.root.adoptedStyleSheets = [sheet];
    this.layer = document.createElement("div");
    this.layer.className = "layer";
    this.root.append(this.layer);
    this.restyle();
    this.watcher.observe(this.el, { attributes: true });
  }

  /** When the page last changed our host or the zoom above it, by performance.now(). */
  get tamperedAt(): number {
    return this.changedAt;
  }

  /** Called after the host was put back or moved, which closes any open popover in it. */
  onMove(f: () => void): void {
    this.moveFns.push(f);
  }

  /** Puts the host where it can be seen and used, and resets anything the page changed on it. */
  ensure(): void {
    const parent = container();
    if (this.el.parentNode !== parent) {
      parent.append(this.el);
      if (this.placed) for (const f of this.moveFns) f();
      this.placed = true;
    }
    this.restyle();
  }

  /** Undoes any change the page made to the host, at once, and notes when it happened. */
  private restyle() {
    // Cancel any CSS zoom above us: a page could shrink our UI to a few pixels and still look normal itself.
    const zoom = String(1 / zoomAbove(this.el));
    const attrs = [...this.el.attributes].map((a) => a.name);
    const clean = this.el.style.cssText === this.written && attrs.every((a) => a === "style");
    if (clean && zoom === this.zoom) return;
    if (this.written) this.changedAt = performance.now();
    for (const [k, v] of [...HOST_STYLE, ["zoom", zoom]] as Array<[string, string]>) this.el.style.setProperty(k, v, "important");
    for (const a of attrs) if (a !== "style") this.el.removeAttribute(a);
    this.written = this.el.style.cssText;
    this.zoom = zoom;
    // Our own writes are not the page's.
    this.watcher.takeRecords();
  }

  colors(): Colors {
    if (this.colorCache) return this.colorCache;
    const cs = getComputedStyle(this.layer);
    const read = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
    this.colorCache = {
      light: read("--light", "#f2dfb3"),
      shade: read("--shelf", "#201c27"),
      night: read("--night", "#121016"),
      lift: read("--lift", "#2a2533"),
    };
    return this.colorCache;
  }
}
