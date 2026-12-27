/**
 * Every icon is drawn on the same 20 x 20 grid with a 1.5 stroke, round caps
 * and joins. Parts marked `fill` are small solid dots.
 */

export interface IconPart {
  d: string;
  fill?: boolean;
}

const circle = (cx: number, cy: number, r: number) =>
  `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${r * 2} 0a${r} ${r} 0 1 0 ${-r * 2} 0z`;

const rect = (x: number, y: number, w: number, h: number, r: number) =>
  `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${-(w - 2 * r)}a${r} ${r} 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a${r} ${r} 0 0 1 ${r} ${-r}z`;

const dot = (cx: number, cy: number, r = 1.1): IconPart => ({ d: circle(cx, cy, r), fill: true });

function star(cx: number, cy: number, outer: number, inner: number): string {
  const points: string[] = [];
  for (let i = 0; i < 10; i += 1) {
    const a = -Math.PI / 2 + (i * Math.PI) / 5;
    const r = i % 2 ? inner : outer;
    points.push(`${(cx + r * Math.cos(a)).toFixed(2)} ${(cy + r * Math.sin(a)).toFixed(2)}`);
  }
  return `M${points.join("L")}z`;
}

const p = (...d: string[]): IconPart[] => d.map((x) => ({ d: x }));

const eye = "M2.5 10S5.25 4.75 10 4.75 17.5 10 17.5 10 14.75 15.25 10 15.25 2.5 10 2.5 10z";

export const ICONS = {
  vault: [...p(rect(3, 4, 14, 11.5, 2.5), circle(10, 9.75, 2.75), "M10 7v.01", "M6 15.5V17", "M14 15.5V17")],
  generator: [...p(rect(3.5, 3.5, 13, 13, 3)), dot(7, 7), dot(10, 10), dot(13, 13)],
  health: p("M10 2.75 16 5v4.6c0 3.9-2.5 6.6-6 7.65-3.5-1.05-6-3.75-6-7.65V5z", "M7.25 10l2 2 3.5-3.75"),
  settings: p("M3.5 6.5H10", circle(12.5, 6.5, 2), "M14.5 6.5h2", "M3.5 13.5h2", circle(7.5, 13.5, 2), "M9.5 13.5h7"),
  search: p(circle(9, 9, 5.25), "M13 13l3.75 3.75"),
  plus: p("M10 4.25v11.5", "M4.25 10h11.5"),
  minus: p("M4.25 10h11.5"),
  copy: p(rect(7, 7, 9.5, 9.5, 2), "M13 7V5.5a2 2 0 0 0-2-2H5.5a2 2 0 0 0-2 2V11a2 2 0 0 0 2 2H7"),
  eye: p(eye, circle(10, 10, 2.25)),
  "eye-off": p(eye, circle(10, 10, 2.25), "M3.75 3.75l12.5 12.5"),
  star: p(star(10, 10.4, 7.25, 3.1)),
  "star-filled": [{ d: star(10, 10.4, 7.25, 3.1), fill: true }],
  more: [dot(4.75, 10, 1.25), dot(10, 10, 1.25), dot(15.25, 10, 1.25)],
  edit: p("M12.75 4.25l3 3L7.5 15.5l-3.75.75.75-3.75z", "M11 6l3 3"),
  trash: p("M3.75 6h12.5", "M8 6V4.25h4V6", "M5.5 6l.7 9.6a1.5 1.5 0 0 0 1.5 1.4h4.6a1.5 1.5 0 0 0 1.5-1.4L14.5 6"),
  restore: p("M5 8h6.75a4 4 0 0 1 0 8H8.5", "M7.75 5 4.75 8l3 3"),
  close: p("M5.25 5.25l9.5 9.5", "M14.75 5.25l-9.5 9.5"),
  check: p("M4.5 10.5 8 14l7.5-8"),
  "arrow-left": p("M15.5 10h-11", "M9 5.5 4.5 10 9 14.5"),
  "arrow-right": p("M4.5 10h11", "M11 5.5l4.5 4.5-4.5 4.5"),
  "chevron-right": p("M8 5l5 5-5 5"),
  "chevron-left": p("M12 5l-5 5 5 5"),
  "chevron-down": p("M5 8l5 5 5-5"),
  external: p("M11.5 3.5h5v5", "M16.5 3.5l-7 7", "M14 11.5v3.5a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 15V7.5A1.5 1.5 0 0 1 5 6h3.5"),
  lock: p(rect(4.25, 8.75, 11.5, 8.25, 2), "M6.75 8.75V6.5a3.25 3.25 0 0 1 6.5 0v2.25", "M10 12v1.75"),
  key: p(circle(7, 13, 3.5), "M9.5 10.5 16.25 3.75", "M13.75 6.25l2 2", "M11.75 8.25l1.5 1.5"),
  globe: p(circle(10, 10, 7), "M3 10h14", "M10 3c1.9 1.9 2.75 4.4 2.75 7S11.9 15.1 10 17c-1.9-1.9-2.75-4.4-2.75-7S8.1 4.9 10 3z"),
  download: p("M10 3.5v9.25", "M6 9l4 4 4-4", "M4 16.5h12"),
  upload: p("M10 13V3.75", "M6 7.5l4-4 4 4", "M4 16.5h12"),
  refresh: p("M16.25 10a6.25 6.25 0 0 1-11.1 3.95", "M3.75 10a6.25 6.25 0 0 1 11.1-3.95", "M15.25 3.25v3.25H12", "M4.75 16.75V13.5H8"),
  warning: [...p("M10 3.25 17.25 16H2.75z", "M10 8.25v3.5"), dot(10, 13.6, 0.95)],
  info: [...p(circle(10, 10, 7), "M10 9v4.75"), dot(10, 6.4, 0.95)],
  note: p("M5.5 3.5h5.75l3.75 3.75v7.75a1.5 1.5 0 0 1-1.5 1.5h-8A1.5 1.5 0 0 1 4 15V5a1.5 1.5 0 0 1 1.5-1.5z", "M11 3.5v4h4", "M7 11h6", "M7 13.75h4"),
  history: p("M3.5 10a6.5 6.5 0 1 0 1.9-4.6", "M3.5 3.5v3.25h3.25", "M10 6.75V10l2.5 1.75"),
  clock: p(circle(10, 10, 7), "M10 6.25V10l2.5 1.75"),
  folder: p("M3.5 6A1.5 1.5 0 0 1 5 4.5h3l1.75 2H15A1.5 1.5 0 0 1 16.5 8v6.5A1.5 1.5 0 0 1 15 16H5a1.5 1.5 0 0 1-1.5-1.5z"),
  puzzle: p("M8.25 5.5a1.75 1.75 0 0 1 3.5 0V6.5H15v3.25h-1a1.75 1.75 0 0 0 0 3.5h1v3.25H5V13.25h1a1.75 1.75 0 0 0 0-3.5H5V6.5h3.25z"),
  printer: p("M6 7.5v-4h8v4", rect(3.5, 7.5, 13, 6.5, 1.75), "M6.25 11.5h7.5v5h-7.5z"),
  user: p(circle(10, 7, 3), "M4.5 16.5c.8-2.9 2.9-4.5 5.5-4.5s4.7 1.6 5.5 4.5"),
  link: p("M8.25 11.75l3.5-3.5", "M9.25 6.25l1.4-1.4a3 3 0 0 1 4.25 4.25l-1.4 1.4", "M10.75 13.75l-1.4 1.4a3 3 0 0 1-4.25-4.25l1.4-1.4"),
  browser: [...p(rect(2.75, 4, 14.5, 12, 2), "M2.75 7.75h14.5"), dot(5.4, 5.9, 0.75), dot(7.6, 5.9, 0.75)],
  import: p("M10 3.25v8.5", "M6.5 8.25 10 11.75l3.5-3.5", "M3.75 12.5v2.75a1.25 1.25 0 0 0 1.25 1.25h10a1.25 1.25 0 0 0 1.25-1.25V12.5"),
  export: p("M10 11.75v-8.5", "M6.5 6.75 10 3.25l3.5 3.5", "M3.75 12.5v2.75a1.25 1.25 0 0 0 1.25 1.25h10a1.25 1.25 0 0 0 1.25-1.25V12.5"),
  update: p(circle(10, 10, 7), "M10 13.5v-7", "M7 9.25l3-3 3 3"),
  qr: [...p(rect(3.5, 3.5, 5, 5, 1), rect(11.5, 3.5, 5, 5, 1), rect(3.5, 11.5, 5, 5, 1)), dot(12.5, 12.5, 1), dot(15.75, 12.5, 1), dot(12.5, 15.75, 1), dot(15.75, 15.75, 1)],
  shield: p("M10 2.75 16 5v4.6c0 3.9-2.5 6.6-6 7.65-3.5-1.05-6-3.75-6-7.65V5z"),
  "win-min": p("M5 10h10"),
  "win-max": p(rect(5, 5, 10, 10, 1)),
  "win-restore": p(rect(5, 7, 8, 8, 1), "M7 5h6.5A1.5 1.5 0 0 1 15 6.5V13"),
  "win-close": p("M5 5l10 10", "M15 5 5 15"),
} satisfies Record<string, IconPart[]>;

export type IconName = keyof typeof ICONS;
