/**
 * One element in the page holds all our UI in a closed shadow root. Page
 * scripts can see that it exists, never what is inside. Styles come from a
 * constructed sheet, which page CSP cannot block, and the page's own CSS
 * cannot reach in.
 */
import tokens from "@obskure/ui/tokens.css?raw";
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

export class Host {
  readonly el: HTMLElement;
  readonly root: ShadowRoot;
  /** Moons live here, under page modals like any page content. */
  readonly layer: HTMLDivElement;
  private colorCache: Colors | null = null;

  constructor() {
    this.el = document.createElement("obskure-ui");
    this.root = this.el.attachShadow({ mode: "closed" });
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(tokens.replace(/:root\b/g, ":host") + CSS);
    this.root.adoptedStyleSheets = [sheet];
    this.layer = document.createElement("div");
    this.layer.className = "layer";
    this.root.append(this.layer);
    this.restyle();
  }

  /** Puts the host back if the page removed it, and resets anything the page changed on it. */
  ensure(): void {
    if (!this.el.isConnected || this.el.parentNode !== document.documentElement) document.documentElement.append(this.el);
    this.restyle();
  }

  private restyle() {
    for (const [k, v] of HOST_STYLE) {
      if (this.el.style.getPropertyValue(k) !== v || this.el.style.getPropertyPriority(k) !== "important") this.el.style.setProperty(k, v, "important");
    }
    for (const a of [...this.el.attributes]) if (a.name !== "style") this.el.removeAttribute(a.name);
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
