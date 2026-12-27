import { useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type ReactNode, type Ref } from "react";
import { cellPixels, resolveColor, useDevicePixelRatio, useReducedMotion } from "./motion";
import { drawNoise } from "./noise";
import { PasswordText } from "./PasswordText";

export interface ObscuredHandle {
  show(): void;
  hide(): void;
  toggle(): void;
}

export interface ObscuredProps {
  /** Fetches the secret on click. The value lives only while it is shown. */
  reveal: () => Promise<string>;
  /** What the secret is, for screen readers: "Password". */
  label: string;
  /** Obscures itself again after this many ms. */
  hideAfter?: number;
  /** Width of the hidden strip in CSS px. Always the same, so length does not leak. */
  width?: number;
  /** How a shown value is drawn. Defaults to coloured Commit Mono. */
  render?: (value: string) => ReactNode;
  onShownChange?: (shown: boolean) => void;
  onError?: (error: unknown) => void;
  disabled?: boolean;
  className?: string;
  ref?: Ref<ObscuredHandle>;
}

const CELL = 2;
const RESOLVE_MS = 350;
const BOIL_MS = 90;

export function Obscured({
  reveal,
  label,
  hideAfter = 30_000,
  width = 144,
  render = (v) => <PasswordText value={v} />,
  onShownChange,
  onError,
  disabled,
  className,
  ref,
}: ObscuredProps) {
  const [value, setValue] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [hover, setHover] = useState(false);
  const request = useRef(0);
  const root = useRef<HTMLSpanElement>(null);
  const strip = useRef<HTMLCanvasElement>(null);
  const over = useRef<HTMLCanvasElement>(null);
  const valueBox = useRef<HTMLSpanElement>(null);
  const valueText = useRef<HTMLSpanElement>(null);
  const seed = useRef(Math.floor(Math.random() * 2 ** 31));
  const dpr = useDevicePixelRatio();
  const reduced = useReducedMotion();
  const cell = cellPixels(CELL, dpr) / dpr;
  const [lineHeight, setLineHeight] = useState(20);
  const shown = value !== null;

  const hide = useCallback(() => {
    request.current += 1;
    setPending(false);
    setValue(null);
  }, []);

  const show = useCallback(() => {
    if (disabled) return;
    const id = ++request.current;
    setPending(true);
    reveal().then(
      (v) => {
        if (id !== request.current) return;
        setPending(false);
        setValue(v);
      },
      (e: unknown) => {
        if (id !== request.current) return;
        setPending(false);
        onError?.(e);
      },
    );
  }, [disabled, reveal, onError]);

  const toggle = useCallback(() => (shown || pending ? hide() : show()), [shown, pending, hide, show]);
  useImperativeHandle(ref, () => ({ show, hide, toggle }), [show, hide, toggle]);

  useEffect(() => onShownChange?.(shown), [shown, onShownChange]);

  useEffect(() => {
    if (!shown) return;
    const timer = window.setTimeout(hide, hideAfter);
    const onVisibility = () => document.visibilityState === "hidden" && hide();
    window.addEventListener("blur", hide);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("blur", hide);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [shown, hide, hideAfter]);

  useEffect(() => {
    if (disabled) hide();
  }, [disabled, hide]);

  useLayoutEffect(() => {
    const lh = root.current ? parseFloat(getComputedStyle(root.current).lineHeight) : NaN;
    if (Number.isFinite(lh) && lh > 0) setLineHeight(Math.round(lh));
  }, []);

  // The hidden strip. It boils while the secret is on its way.
  useEffect(() => {
    const canvas = strip.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx || shown) return;
    const color = resolveColor(canvas, hover || pending ? "var(--ash)" : "var(--smoke)");
    const paint = () => drawNoise(ctx, { cols: canvas.width, rows: canvas.height, seed: seed.current, color });
    paint();
    if (!pending || reduced) return;
    const timer = window.setInterval(() => {
      seed.current = (seed.current * 1103515245 + 12345) >>> 0;
      paint();
    }, BOIL_MS);
    return () => window.clearInterval(timer);
  }, [shown, hover, pending, reduced, width, lineHeight, cell]);

  // Resolve left to right: a dithered edge sweeps across and leaves the text behind.
  useLayoutEffect(() => {
    const box = valueBox.current;
    const text = valueText.current;
    const canvas = over.current;
    const ctx = canvas?.getContext("2d");
    if (!shown || !box || !text || !canvas || !ctx) return;
    if (reduced) {
      canvas.style.display = "none";
      text.style.clipPath = "";
      return;
    }
    const w = Math.max(box.offsetWidth, width);
    const h = box.offsetHeight;
    const cols = Math.ceil(w / cell);
    const rows = Math.max(1, Math.round(h / cell));
    canvas.width = cols;
    canvas.height = rows;
    canvas.style.width = `${cols * cell}px`;
    canvas.style.height = `${rows * cell}px`;
    canvas.style.display = "block";
    const color = resolveColor(canvas, "var(--ash)");
    const lines = Math.max(1, Math.round(h / lineHeight));
    const band = Math.max(6, Math.round(cols * 0.35));
    const start = performance.now();
    let raf = requestAnimationFrame(function tick(now) {
      const t = Math.min(1, (now - start) / RESOLVE_MS);
      if (t >= 1) {
        canvas.style.display = "none";
        text.style.clipPath = "";
        return;
      }
      const clearTo = (1 - (1 - t) ** 2) * (cols + band) - band;
      drawNoise(ctx, { cols, rows, seed: seed.current, color, clearTo, band, lines });
      text.style.clipPath = `inset(0 ${Math.max(0, w - (clearTo + band / 2) * cell)}px 0 0)`;
      raf = requestAnimationFrame(tick);
    });
    text.style.clipPath = "inset(0 100% 0 0)";
    return () => {
      cancelAnimationFrame(raf);
      text.style.clipPath = "";
    };
  }, [shown, reduced, width, cell, lineHeight]);

  const cols = Math.round(width / cell);
  const rows = Math.max(1, Math.round(lineHeight / cell));

  return (
    <span
      ref={root}
      className={["ob-obscured", className].filter(Boolean).join(" ")}
      data-state={shown ? "shown" : pending ? "pending" : "hidden"}
    >
      <button
        type="button"
        className="ob-obscured-btn"
        disabled={disabled}
        aria-pressed={shown}
        aria-label={shown ? undefined : `Show ${label.toLowerCase()}`}
        onClick={toggle}
        onKeyDown={(e) => {
          if (e.key === "Escape" && shown) {
            e.stopPropagation();
            hide();
          }
        }}
        onPointerEnter={() => setHover(true)}
        onPointerLeave={() => setHover(false)}
      >
        {shown ? (
          <span className="ob-obscured-value" ref={valueBox} style={{ minWidth: width }}>
            <span className="ob-obscured-text" ref={valueText}>
              {render(value)}
            </span>
            <canvas ref={over} className="ob-obscured-over" aria-hidden />
          </span>
        ) : (
          <canvas
            ref={strip}
            className="ob-obscured-strip"
            width={cols}
            height={rows}
            style={{ width: cols * cell, height: rows * cell }}
            aria-hidden
          />
        )}
      </button>
    </span>
  );
}
