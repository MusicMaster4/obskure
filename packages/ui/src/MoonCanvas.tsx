import { useEffect, useLayoutEffect, useRef, type CSSProperties } from "react";
import { drawMoon } from "./moon";
import { cellPixels, easeInOut, resolveColor, useDevicePixelRatio, useReducedMotion } from "./motion";

export interface MoonProps {
  /** 0 (new) to 1 (full). Changes are eased. */
  phase: number;
  /** Diameter in dither cells. */
  cells: number;
  /** CSS pixels per cell before rounding to whole device pixels. */
  scale?: number;
  /** Colour of the unlit disc. Null leaves it transparent. */
  shade?: string | null;
  light?: string;
  /** Length of a phase change in ms. */
  duration?: number;
  /** Change this number to shake the moon once. */
  shake?: number;
  /** Accessible name. Without it the moon is decoration. */
  label?: string;
  className?: string;
  style?: CSSProperties;
}

const FRAME = 1000 / 30;

export function Moon({
  phase,
  cells,
  scale = 2,
  shade = "var(--shelf)",
  light = "var(--light)",
  duration = 720,
  shake = 0,
  label,
  className,
  style,
}: MoonProps) {
  const ref = useRef<HTMLCanvasElement>(null);
  const drawn = useRef<number | null>(null);
  const reduced = useReducedMotion();
  const dpr = useDevicePixelRatio();
  const size = (cells * cellPixels(scale, dpr)) / dpr;
  const target = Math.min(1, Math.max(0, phase));

  // Before the browser paints, so a new window never shows an empty canvas first.
  useLayoutEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const colors = { light: resolveColor(canvas, light), shade: shade ? resolveColor(canvas, shade) : undefined };
    const paint = (p: number) => {
      drawMoon(ctx, { phase: p, cells, ...colors });
      drawn.current = p;
    };
    const from = drawn.current;
    drawn.current = null;
    if (from === null || reduced || Math.abs(from - target) < 0.002) {
      paint(target);
      return;
    }
    const start = performance.now();
    let last = 0;
    let raf = requestAnimationFrame(function tick(now) {
      const t = Math.min(1, (now - start) / duration);
      if (t >= 1) return paint(target);
      if (now - last >= FRAME) {
        last = now;
        paint(from + (target - from) * easeInOut(t));
      }
      raf = requestAnimationFrame(tick);
    });
    return () => {
      cancelAnimationFrame(raf);
      if (drawn.current === null) drawn.current = from;
    };
  }, [target, cells, light, shade, duration, reduced]);

  useEffect(() => {
    if (!shake || reduced) return;
    const anim = ref.current?.animate(
      [0, -7, 6, -4, 2, 0].map((x) => ({ transform: `translateX(${x}px)` })),
      { duration: 380, easing: "ease-out" },
    );
    return () => anim?.cancel();
  }, [shake, reduced]);

  return (
    <canvas
      ref={ref}
      width={cells}
      height={cells}
      className={className ? `ob-moon ${className}` : "ob-moon"}
      style={{ width: size, height: size, ...style }}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  );
}
