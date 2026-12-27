import { bayer } from "./moon";

/** Small seeded generator so a strip keeps its pattern between repaints. */
export function random(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export interface NoiseOptions {
  cols: number;
  rows: number;
  seed: number;
  color: string;
  /** Columns left of this are clear, with a dithered edge `band` wide. */
  clearTo?: number;
  band?: number;
  /** Rows of text, for a multi-line box. */
  lines?: number;
}

/**
 * A strip of one-bit noise shaped like a line of text: dense in the middle,
 * thinning to nothing at the top and bottom of each line.
 */
export function drawNoise(ctx: CanvasRenderingContext2D, o: NoiseOptions): void {
  const { cols, rows, color } = o;
  const lines = Math.max(1, o.lines ?? 1);
  const clearTo = o.clearTo ?? -Infinity;
  const band = o.band ?? 1;
  const next = random(o.seed);
  ctx.clearRect(0, 0, cols, rows);
  ctx.fillStyle = color;
  const perLine = rows / lines;
  for (let y = 0; y < rows; y += 1) {
    const v = ((y % perLine) + 0.5) / perLine;
    const edge = Math.abs(v - 0.5) * 2;
    const density = 0.6 * Math.max(0, 1 - edge ** 2.4 * 1.15);
    for (let x = 0; x < cols; x += 1) {
      const n = next() * 0.55 + bayer(x, y) * 0.45;
      let d = density;
      if (x < clearTo) continue;
      if (x < clearTo + band) d *= (x - clearTo) / band;
      if (n < d) ctx.fillRect(x, y, 1, 1);
    }
  }
}
