/**
 * Strict visibility, for anything that decides whether to fill. Pages have
 * hidden fields behind opacity, filters, clipping, blend modes and overlays
 * to collect credentials without the user seeing a form.
 */
import { parentOf } from "./scan";

const MIN_WIDTH = 24;
const MIN_HEIGHT = 10;
const MIN_OPACITY = 0.6;
const HUG = 32;
const SAFE_FILTER = /^(none|drop-shadow\([^)]*\))$/;

/** Opacity, filters, blend modes and clipping on the element and every ancestor, across shadow roots. */
export function styleVisible(el: Element): boolean {
  let opacity = 1;
  for (let n: Element | null = el; n; n = parentOf(n)) {
    const cs = getComputedStyle(n);
    if (cs.visibility !== "visible" && n === el) return false;
    if (cs.display === "none" || cs.contentVisibility === "hidden") return false;
    opacity *= Number.parseFloat(cs.opacity);
    if (opacity < MIN_OPACITY) return false;
    if (!SAFE_FILTER.test(cs.filter.trim())) return false;
    if (cs.mixBlendMode !== "normal") return false;
    if (cs.clipPath !== "none") return false;
    if (cs.clip !== "auto" && cs.position === "absolute") return false;
  }
  return true;
}

export function inViewport(r: DOMRect): boolean {
  return r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;
}

/** Nothing else is drawn over the field: at least two of three points along it hit the field or its label. */
export function uncovered(el: HTMLInputElement, ignore: Element | null): boolean {
  const r = el.getBoundingClientRect();
  const y = r.top + r.height / 2;
  const xs = [r.left + r.width * 0.2, r.left + r.width * 0.45, r.left + r.width * 0.65];
  let hits = 0;
  for (const x of xs) {
    if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
    const stack = document.elementsFromPoint(x, y).filter((n) => n !== ignore);
    const top = deepest(stack[0] ?? null, x, y, ignore);
    if (top && belongsTo(top, el)) hits += 1;
  }
  return hits >= 2;
}

/** elementsFromPoint stops at shadow hosts; follow open shadow roots down. */
function deepest(n: Element | null, x: number, y: number, ignore: Element | null): Element | null {
  let cur = n;
  for (let i = 0; cur && cur.shadowRoot && i < 10; i += 1) {
    const inner = cur.shadowRoot.elementsFromPoint(x, y).filter((e) => e !== ignore && e !== cur)[0];
    if (!inner || inner === cur) break;
    cur = inner;
  }
  return cur;
}

function belongsTo(top: Element, el: HTMLInputElement): boolean {
  if (top === el) return true;
  const label = top.closest("label");
  if (label && label.control === el) return true;
  if (el.labels && [...el.labels].some((l) => l.contains(top))) return true;
  // A placeholder, floating label or icon the site draws over its own field:
  // smaller than the field and inside the wrapper that hugs it.
  const f = el.getBoundingClientRect();
  const t = top.getBoundingClientRect();
  if (t.width * t.height >= f.width * f.height * 0.5) return false;
  const wrapper = hugging(el, f);
  return wrapper !== null && wrapper.contains(top);
}

/** The outermost of the field's three nearest ancestors that is not much larger than the field. */
function hugging(el: HTMLInputElement, f: DOMRect): Element | null {
  let found: Element | null = null;
  let n: Element | null = el.parentElement;
  for (let i = 0; n && i < 3; i += 1, n = n.parentElement) {
    const r = n.getBoundingClientRect();
    if (r.left < f.left - HUG || r.right > f.right + HUG || r.top < f.top - HUG || r.bottom > f.bottom + HUG) break;
    found = n;
  }
  return found;
}

export function fieldVisible(el: HTMLInputElement): boolean {
  if (!el.isConnected || el.disabled || el.readOnly) return false;
  if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true })) return false;
  const r = el.getBoundingClientRect();
  if (r.width < MIN_WIDTH || r.height < MIN_HEIGHT) return false;
  // Moved off the page, where nobody can see it. Login pages do not scroll sideways.
  if (r.right < -50 || r.left > innerWidth + 50 || r.bottom < -100 - scrollY) return false;
  return styleVisible(el);
}

/** On screen now, with nothing drawn over it: for fills nobody clicked and for the field a click started from. */
export function inSight(el: HTMLInputElement, ignore: Element | null): boolean {
  return fieldVisible(el) && inViewport(el.getBoundingClientRect()) && uncovered(el, ignore);
}

/** The CSS zoom of everything above `el`, across shadow roots. */
export function zoomAbove(el: Element): number {
  let zoom = 1;
  for (let n = parentOf(el); n; n = parentOf(n)) zoom *= Number.parseFloat(getComputedStyle(n).zoom) || 1;
  return zoom;
}

/** The zoom `el` is drawn at, its own included. */
export function zoomOf(el: Element): number {
  return zoomAbove(el) * (Number.parseFloat(getComputedStyle(el).zoom) || 1);
}

/** One-character code boxes are small; they only need to be there and readable. */
export function boxVisible(el: HTMLInputElement): boolean {
  if (!el.isConnected || el.disabled || el.readOnly) return false;
  const r = el.getBoundingClientRect();
  return r.width >= 8 && r.height >= 10 && styleVisible(el);
}
