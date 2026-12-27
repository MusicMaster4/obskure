/**
 * The 16px moon at the right end of each field we can help with. It sits in
 * a normal fixed layer, so page dialogs cover it like any other content.
 */
import type { MenuKind } from "../../shared/messages";
import { looksVisible } from "../scan";
import { inViewport, styleVisible, uncovered } from "../visible";
import { el, paintMoon } from "./art";
import type { Host } from "./host";

const BOX = 20;
const MOON = 16;
const INSET = 6;
const MAX = 8;

export interface MoonTarget {
  el: HTMLInputElement;
  kind: MenuKind;
  /** Beside the field instead of inside it, for one-character code boxes. */
  outside?: boolean;
}

interface Placed {
  target: MoonTarget;
  node: HTMLDivElement;
  canvas: HTMLCanvasElement;
}

export class Moons {
  private placed = new Map<HTMLInputElement, Placed>();
  private phase = 0;
  private raf = 0;

  constructor(
    private readonly host: Host,
    private readonly activate: (target: MoonTarget) => void,
  ) {
    const schedule = () => this.schedule();
    window.addEventListener("scroll", schedule, { capture: true, passive: true });
    window.addEventListener("resize", schedule, { passive: true });
  }

  set(targets: MoonTarget[]): void {
    const keep = new Set(targets.slice(0, MAX).map((t) => t.el));
    for (const [field, p] of this.placed) {
      if (!keep.has(field)) {
        p.node.remove();
        this.placed.delete(field);
      }
    }
    for (const t of targets.slice(0, MAX)) {
      const known = this.placed.get(t.el);
      if (known) {
        known.target = t;
        continue;
      }
      this.placed.set(t.el, this.create(t));
    }
    this.schedule();
  }

  setPhase(ready: boolean): void {
    const phase = ready ? 1 : 0;
    if (phase === this.phase) return;
    this.phase = phase;
    for (const p of this.placed.values()) this.paint(p.canvas);
  }

  /** Moves every moon to its field. Cheap enough for scroll and resize. */
  schedule(): void {
    if (this.raf) return;
    this.raf = requestAnimationFrame(() => {
      this.raf = 0;
      this.position();
    });
  }

  private create(target: MoonTarget): Placed {
    const node = el("div", "moon");
    node.setAttribute("role", "button");
    node.setAttribute("aria-label", "Obskure");
    node.title = "Obskure";
    node.hidden = true;
    const canvas = document.createElement("canvas");
    this.paint(canvas);
    node.append(canvas);
    node.addEventListener("pointerdown", (e) => {
      if (!e.isTrusted || e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      const p = [...this.placed.values()].find((x) => x.node === node);
      if (p) this.activate(p.target);
    });
    node.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
    });
    this.host.layer.append(node);
    return { target, node, canvas };
  }

  private paint(canvas: HTMLCanvasElement) {
    const c = this.host.colors();
    paintMoon(canvas, MOON, this.phase, c, this.phase ? c.night : c.lift);
  }

  private position() {
    this.host.ensure();
    // Inside a transformed dialog, fixed positions start at the dialog, not the viewport.
    const origin = this.host.layer.getBoundingClientRect();
    const put = (node: HTMLDivElement, left: number, top: number) => {
      node.style.left = `${Math.round(left - origin.left)}px`;
      node.style.top = `${Math.round(top - origin.top)}px`;
      node.hidden = false;
    };
    for (const p of this.placed.values()) {
      const f = p.target.el;
      const r = f.getBoundingClientRect();
      const outside = p.target.outside === true;
      const wide = outside || r.width >= 60;
      const fits = wide && r.height >= 18 && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth;
      // A field faded, clipped or covered by the page gets no moon: nobody would know what they click.
      // Nor does one we could not fill, such as a password typed on the site's own keypad.
      const usable = !f.readOnly && !f.disabled;
      if (!fits || !usable || !looksVisible(f) || !styleVisible(f) || (inViewport(r) && !uncovered(f, this.host.el))) {
        p.node.hidden = true;
        continue;
      }
      const top = r.top + (r.height - BOX) / 2;
      if (outside) {
        put(p.node, Math.min(r.right + INSET, innerWidth - BOX), top);
        continue;
      }
      let left = r.right - INSET - BOX;
      // Step left of a reveal button or icon the site put at the end of the field.
      let hit = document.elementsFromPoint(left + BOX / 2, top + BOX / 2).find((n) => n !== this.host.el);
      if (hit && hit !== f && !hit.contains(f) && f.parentElement?.contains(hit)) {
        // The whole button, not the icon inside it.
        while (hit.parentElement && hit.parentElement !== f.parentElement && !hit.parentElement.contains(f)) hit = hit.parentElement;
        const h = hit.getBoundingClientRect();
        if (h.width < 60) left = h.left - 4 - BOX;
      }
      put(p.node, left, top);
    }
  }
}
