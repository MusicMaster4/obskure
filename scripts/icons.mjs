/**
 * Generates the app and tray icons from the moon in packages/ui/src/moon.ts.
 * Every size is drawn on its own pixel grid, never scaled down, so the dither
 * stays crisp at 16 px.
 *
 *   bun scripts/icons.mjs [--preview <dir>]
 *
 * Writes app/src-tauri/icons: icon.ico (16 to 256), the PNGs tauri.conf.json
 * lists, and tray-unlocked-N.png / tray-locked-N.png at 16, 20, 24 and 32 px
 * (100 to 200 % scaling). --preview also writes 8x enlargements to <dir>.
 */
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { bayer, moonlight } from "../packages/ui/src/moon.ts";
import { blend, canvas, enlarge, fill, hex, ico, png } from "./lib/image.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const OUT = path.join(ROOT, "app", "src-tauri", "icons");

// From packages/ui/src/tokens.css.
const NIGHT = hex("#121016");
const CHAMBER = hex("#18151d");
const LIFT = hex("#2a2533");
const LINE_STRONG = hex("#423b4f");
const ASH = hex("#a49bac");
const LIGHT = hex("#f2dfb3");

/** Waxing gibbous: the terminator shows the dither, the disc still reads as a moon. */
const ICON_PHASE = 0.74;

/**
 * Per size: moon diameter in cells, pixels per cell, corner radius. Small
 * sizes use one pixel per cell; from 32 px the cells grow so the grain stays
 * visible, as in the app (the rail moon is 16 cells of 2 px).
 */
export const APP_LAYOUT = {
  16: { cells: 12, cell: 1, radius: 3 },
  20: { cells: 14, cell: 1, radius: 4 },
  24: { cells: 18, cell: 1, radius: 5 },
  32: { cells: 12, cell: 2, radius: 7 },
  40: { cells: 15, cell: 2, radius: 9 },
  48: { cells: 18, cell: 2, radius: 10 },
  64: { cells: 24, cell: 2, radius: 14 },
  128: { cells: 32, cell: 3, radius: 28 },
  256: { cells: 48, cell: 4, radius: 56 },
};
export const ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 256];
export const TRAY_SIZES = [16, 20, 24, 32];

/** Fraction of the pixel inside a rounded square, supersampled 4 x 4. */
function roundedCoverage(x, y, size, radius) {
  let inside = 0;
  for (let sy = 0; sy < 4; sy += 1) {
    for (let sx = 0; sx < 4; sx += 1) {
      const px = x + (sx + 0.5) / 4;
      const py = y + (sy + 0.5) / 4;
      const cx = Math.min(Math.max(px, radius), size - radius);
      const cy = Math.min(Math.max(py, radius), size - radius);
      if ((px - cx) ** 2 + (py - cy) ** 2 <= radius * radius) inside += 1;
    }
  }
  return inside / 16;
}

/** Paints the moon cell by cell; `shade` colours the unlit disc. */
function paintMoon(img, { left, top, cells, cell, phase, light, shade }) {
  const half = cells / 2;
  for (let j = 0; j < cells; j += 1) {
    for (let i = 0; i < cells; i += 1) {
      const b = moonlight((i + 0.5 - half) / half, (j + 0.5 - half) / half, phase);
      if (b < 0) continue;
      const lit = phase > 0.001 && b > bayer(i, j);
      const color = lit ? light : shade;
      if (color) fill(img, left + i * cell, top + j * cell, cell, cell, color);
    }
  }
}

export function renderAppIcon(size) {
  const layout = APP_LAYOUT[size];
  if (!layout) throw new Error(`no layout for ${size} px`);
  const img = canvas(size, size);
  // Hard corners while pixels are big; smooth ones once they are not.
  const smooth = size >= 64;
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const c = roundedCoverage(x, y, size, layout.radius);
      const alpha = smooth ? c : c >= 0.5 ? 1 : 0;
      if (alpha > 0) blend(img, x, y, [...CHAMBER.slice(0, 3), Math.round(alpha * 255)]);
    }
  }
  // A one pixel edge so the square holds on a dark taskbar.
  if (size >= 32) {
    for (let y = 0; y < size; y += 1) {
      for (let x = 0; x < size; x += 1) {
        const outer = roundedCoverage(x, y, size, layout.radius);
        const inner = roundedCoverage(x - 1, y - 1, size - 2, layout.radius - 1);
        const edge = Math.max(0, outer - inner);
        const alpha = smooth ? edge : edge >= 0.5 ? 1 : 0;
        if (alpha > 0) blend(img, x, y, [...LINE_STRONG.slice(0, 3), Math.round(alpha * 255)]);
      }
    }
  }
  const span = layout.cells * layout.cell;
  const offset = Math.floor((size - span) / 2);
  paintMoon(img, { left: offset, top: offset, cells: layout.cells, cell: layout.cell, phase: ICON_PHASE, light: LIGHT, shade: LIFT });
  return img;
}

/**
 * Tray: a bare disc with a one pixel rim in the opposite tone, so both read
 * on light and dark taskbars. Unlocked is the full moon with a dark rim,
 * locked the new moon with a pale one.
 */
export function renderTrayIcon(size, state) {
  if (!TRAY_SIZES.includes(size)) throw new Error(`no tray layout for ${size} px`);
  if (state !== "unlocked" && state !== "locked") throw new Error(`unknown tray state: ${state}`);
  const img = canvas(size, size);
  const rim = state === "unlocked" ? NIGHT : ASH;
  const half = size / 2;
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      if (moonlight((x + 0.5 - half) / half, (y + 0.5 - half) / half, 1) >= 0) blend(img, x, y, rim);
    }
  }
  // One pixel cells at every size: larger cells would break the rim.
  paintMoon(img, {
    left: 1,
    top: 1,
    cells: size - 2,
    cell: 1,
    phase: state === "unlocked" ? 1 : 0,
    light: LIGHT,
    shade: state === "unlocked" ? LIFT : NIGHT,
  });
  return img;
}

export function iconFiles() {
  const app = Object.fromEntries(Object.keys(APP_LAYOUT).map((s) => [s, renderAppIcon(Number(s))]));
  const files = {
    "icon.ico": ico(ICO_SIZES.map((s) => app[s])),
    "32x32.png": png(app[32]),
    "128x128.png": png(app[128]),
    "128x128@2x.png": png(app[256]),
    "icon.png": png(app[256]),
  };
  for (const size of TRAY_SIZES) {
    files[`tray-unlocked-${size}.png`] = png(renderTrayIcon(size, "unlocked"));
    files[`tray-locked-${size}.png`] = png(renderTrayIcon(size, "locked"));
  }
  return files;
}

/** Every icon enlarged 8x on a light and a dark strip, for looking at them. */
function writePreviews(dir) {
  mkdirSync(dir, { recursive: true });
  for (const size of Object.keys(APP_LAYOUT).map(Number)) {
    writeFileSync(path.join(dir, `app-${size}.png`), png(enlarge(renderAppIcon(size), size <= 64 ? 8 : 2)));
  }
  for (const background of ["#f3f3f3", "#1c1c1c"]) {
    const factor = 8;
    const strip = canvas(TRAY_SIZES.reduce((n, s) => n + s + 4, 4) * 2 * factor, 40 * factor);
    fill(strip, 0, 0, strip.width, strip.height, hex(background));
    let x = 4;
    for (const state of ["unlocked", "locked"]) {
      for (const size of TRAY_SIZES) {
        const big = enlarge(renderTrayIcon(size, state), factor);
        for (let j = 0; j < big.height; j += 1) {
          for (let i = 0; i < big.width; i += 1) {
            const s = (j * big.width + i) * 4;
            if (big.data[s + 3]) blend(strip, x * factor + i, 4 * factor + j, Array.from(big.data.subarray(s, s + 4)));
          }
        }
        x += size + 4;
      }
    }
    writeFileSync(path.join(dir, `tray-on-${background.slice(1)}.png`), png(strip));
  }
}

if (import.meta.main) {
  const files = iconFiles();
  mkdirSync(OUT, { recursive: true });
  for (const [name, bytes] of Object.entries(files)) writeFileSync(path.join(OUT, name), bytes);
  console.log(`wrote ${Object.keys(files).length} icons to ${path.relative(ROOT, OUT)}`);
  const i = process.argv.indexOf("--preview");
  if (i > 0) writePreviews(path.resolve(process.argv[i + 1] ?? "icon-preview"));
}
