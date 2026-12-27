/**
 * The moon: a sphere lit from one side and reduced to one-bit pixels with an
 * ordered dither. Its phase carries state everywhere in Obskure.
 *
 *   phase 0    new moon   locked, or time run out
 *   phase 1    full moon  unlocked, or time just started
 */

// prettier-ignore
const BAYER = [
   0, 48, 12, 60,  3, 51, 15, 63,
  32, 16, 44, 28, 35, 19, 47, 31,
   8, 56,  4, 52, 11, 59,  7, 55,
  40, 24, 36, 20, 43, 27, 39, 23,
   2, 50, 14, 62,  1, 49, 13, 61,
  34, 18, 46, 30, 33, 17, 45, 29,
  10, 58,  6, 54,  9, 57,  5, 53,
  42, 26, 38, 22, 41, 25, 37, 21,
].map((v) => (v + 0.5) / 64);

export const bayer = (x: number, y: number) => BAYER[(y & 7) * 8 + (x & 7)]!;

/** Dark seas and craters, in unit-disc coordinates: x, y, radius, depth. */
const SEAS: ReadonlyArray<readonly [number, number, number, number]> = [
  [-0.36, -0.36, 0.34, 0.34],
  [0.12, -0.42, 0.24, 0.3],
  [0.36, -0.16, 0.25, 0.32],
  [-0.52, 0.06, 0.3, 0.26],
  [0.6, 0.12, 0.16, 0.24],
  [-0.16, 0.3, 0.2, 0.18],
  [0.12, 0.66, 0.09, -0.3],
  [-0.2, 0.02, 0.07, -0.22],
];

function albedo(x: number, y: number): number {
  let a = 1;
  for (const [cx, cy, r, depth] of SEAS) {
    const d = Math.hypot(x - cx, y - cy) / r;
    if (d < 1) a -= depth * (1 - d * d) ** 0.6;
  }
  return a;
}

export interface MoonOptions {
  /** 0 (new) to 1 (full). */
  phase: number;
  /** Diameter in dither cells. Fewer cells, coarser grain. */
  cells: number;
  light: string;
  /** Colour of the unlit disc. Omit to leave it transparent. */
  shade?: string;
  /** Rotation of the light, radians. */
  tilt?: number;
}

/** Brightness 0..1 at a point of the unit disc, or -1 outside it. */
export function moonlight(x: number, y: number, phase: number, tilt = -0.42): number {
  const r2 = x * x + y * y;
  if (r2 > 1) return -1;
  const z = Math.sqrt(1 - r2);
  const c = Math.cos(tilt);
  const s = Math.sin(tilt);
  const u = x * c + y * s;
  const angle = (1 - Math.min(1, Math.max(0, phase))) * Math.PI;
  const lambert = u * Math.sin(angle) + z * Math.cos(angle);
  if (lambert <= 0) return 0;
  return Math.min(1, lambert ** 0.62 * 1.18) * albedo(x, y);
}

/** Paints one frame. The canvas is sized in cells; scale it up with CSS. */
export function drawMoon(ctx: CanvasRenderingContext2D, o: MoonOptions): void {
  const n = o.cells;
  ctx.clearRect(0, 0, n, n);
  const half = n / 2;
  for (let y = 0; y < n; y += 1) {
    for (let x = 0; x < n; x += 1) {
      const b = moonlight((x + 0.5 - half) / half, (y + 0.5 - half) / half, o.phase, o.tilt);
      if (b < 0) continue;
      const lit = o.phase > 0.001 && b > bayer(x, y);
      const fill = lit ? o.light : o.shade;
      if (!fill) continue;
      ctx.fillStyle = fill;
      ctx.fillRect(x, y, 1, 1);
    }
  }
}
