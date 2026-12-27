/** Moon canvases and the few glyphs the in-page UI draws. Built with DOM calls only, never from markup strings. */
import { drawMoon } from "@obskure/ui/moon";
import type { Colors } from "./host";

/**
 * A moon `css` pixels wide with whole device pixels per cell, so the dither
 * stays crisp at any zoom.
 */
export function moonCanvas(css: number, phase: number, colors: Colors, shade: string): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  paintMoon(canvas, css, phase, colors, shade);
  return canvas;
}

export function paintMoon(canvas: HTMLCanvasElement, css: number, phase: number, colors: Colors, shade: string): void {
  const dpr = window.devicePixelRatio || 1;
  const device = Math.max(css, Math.round(css * dpr));
  const scale = device >= css * 2 ? 2 : 1;
  const cells = Math.floor(device / scale);
  canvas.width = cells;
  canvas.height = cells;
  canvas.style.width = `${(cells * scale) / dpr}px`;
  canvas.style.height = `${(cells * scale) / dpr}px`;
  const ctx = canvas.getContext("2d");
  if (ctx) drawMoon(ctx, { phase, cells, light: colors.light, shade });
}

const SVG = "http://www.w3.org/2000/svg";

function icon(paths: string[]): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 20 20");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.5");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  for (const d of paths) {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

/** The key icon from the shared set, for the generator row. */
export const keyIcon = () => icon(["M3.5 13a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0 -7 0z", "M9.5 10.5 16.25 3.75", "M13.75 6.25l2 2", "M11.75 8.25l1.5 1.5"]);

/** The close icon from the shared set. */
export const closeIcon = () => icon(["M5.25 5.25l9.5 9.5", "M14.75 5.25l-9.5 9.5"]);

/** A shortcut as Chrome writes it, "Ctrl+Shift+L", drawn as small keys. */
export function keysOf(shortcut: string): HTMLSpanElement {
  const keys = el("span", "keys");
  for (const k of shortcut.split("+").filter(Boolean).slice(0, 4)) keys.append(el("kbd", "", k.slice(0, 12)));
  return keys;
}

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, className?: string, text?: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) setText(node, text);
  return node;
}

/**
 * Text drawn as CSS generated content, never as text nodes: the page can call
 * window.find("a guess") and learn whether it is on screen, even inside a
 * closed shadow root, but neither it nor find-in-page searches generated content.
 */
export function setText(node: HTMLElement, text: string): void {
  node.replaceChildren();
  node.setAttribute("data-t", text);
}
