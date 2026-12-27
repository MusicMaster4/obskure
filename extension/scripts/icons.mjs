// Toolbar and store icons: the dithered moon on a night tile, so it reads on light and dark toolbars.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { bayer, moonlight } from "@obskure/ui/moon";
import { encodePng } from "./png.mjs";

const require = createRequire(import.meta.url);

/** Colours come from the design tokens, never from here. */
export function tokens() {
  const css = readFileSync(require.resolve("@obskure/ui/tokens.css"), "utf8");
  const read = (name) => {
    const m = new RegExp(`--${name}:\\s*(#[0-9a-fA-F]{6})`).exec(css);
    if (!m) throw new Error(`token --${name} missing from tokens.css`);
    return m[1];
  };
  return { night: read("night"), light: read("light"), shade: read("lift") };
}

const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));

/** Tile size in px, moon cells, px per cell. */
export const SIZES = {
  16: { cells: 12, scale: 1, radius: 3 },
  32: { cells: 12, scale: 2, radius: 6 },
  48: { cells: 18, scale: 2, radius: 9 },
  128: { cells: 48, scale: 2, radius: 24 },
};

function insideTile(x, y, size, r) {
  const cx = Math.min(Math.max(x + 0.5, r), size - r);
  const cy = Math.min(Math.max(y + 0.5, r), size - r);
  return Math.hypot(x + 0.5 - cx, y + 0.5 - cy) <= r;
}

export function drawIcon(size, phase, colors = tokens()) {
  const { cells, scale, radius } = SIZES[size];
  const night = rgb(colors.night);
  const light = rgb(colors.light);
  const shade = rgb(colors.shade);
  const px = new Uint8Array(size * size * 4);
  const offset = (size - cells * scale) / 2;
  const half = cells / 2;
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      if (!insideTile(x, y, size, radius)) continue;
      let color = night;
      const cx = Math.floor((x - offset) / scale);
      const cy = Math.floor((y - offset) / scale);
      if (cx >= 0 && cy >= 0 && cx < cells && cy < cells) {
        const b = moonlight((cx + 0.5 - half) / half, (cy + 0.5 - half) / half, phase);
        if (b >= 0) color = phase > 0.001 && b > bayer(cx, cy) ? light : shade;
      }
      px.set([...color, 255], (y * size + x) * 4);
    }
  }
  return encodePng(size, size, px);
}

/** Every file the manifest and the worker refer to. */
export function iconFiles() {
  const files = {};
  for (const [phase, value] of [["full", 1], ["new", 0]]) {
    for (const size of [16, 32, 48, 128]) files[`icons/${phase}-${size}.png`] = drawIcon(size, value);
  }
  return files;
}
