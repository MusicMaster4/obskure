import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

export type Side = "top" | "bottom" | "left" | "right";

export interface TooltipProps {
  label: ReactNode;
  side?: Side;
  /** Hover delay in ms. Keyboard focus shows it at once. */
  delay?: number;
  /** Shortcut shown after the label, like "Ctrl C". */
  keys?: string;
  disabled?: boolean;
  children: ReactNode;
}

const GAP = 8;
const EDGE = 6;

/**
 * Visual only: the wrapped control must carry its own accessible name.
 * Rendered in a portal so scrolling containers never clip it.
 */
export function Tooltip({ label, side = "top", delay = 450, keys, disabled, children }: TooltipProps) {
  const anchor = useRef<HTMLSpanElement>(null);
  const tip = useRef<HTMLDivElement>(null);
  const timer = useRef(0);
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ x: number; y: number; side: Side } | null>(null);
  const id = useId();

  const target = () => anchor.current?.firstElementChild as HTMLElement | null;
  const show = (wait: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setOpen(true), wait);
  };
  const hide = () => {
    window.clearTimeout(timer.current);
    setOpen(false);
    setPos(null);
  };

  useEffect(() => () => window.clearTimeout(timer.current), []);
  useEffect(() => {
    if (disabled) hide();
  }, [disabled]);

  useEffect(() => {
    if (!open) return;
    const close = () => hide();
    window.addEventListener("scroll", close, true);
    window.addEventListener("blur", close);
    window.addEventListener("pointerdown", close, true);
    window.addEventListener("keydown", close, true);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("blur", close);
      window.removeEventListener("pointerdown", close, true);
      window.removeEventListener("keydown", close, true);
    };
  }, [open]);

  useLayoutEffect(() => {
    const el = target();
    const t = tip.current;
    if (!open || !el || !t) return;
    const a = el.getBoundingClientRect();
    const w = t.offsetWidth;
    const h = t.offsetHeight;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    let s = side;
    if (s === "top" && a.top - h - GAP < EDGE) s = "bottom";
    else if (s === "bottom" && a.bottom + h + GAP > vh - EDGE) s = "top";
    else if (s === "left" && a.left - w - GAP < EDGE) s = "right";
    else if (s === "right" && a.right + w + GAP > vw - EDGE) s = "left";
    let x = s === "left" ? a.left - w - GAP : s === "right" ? a.right + GAP : a.left + a.width / 2 - w / 2;
    let y = s === "top" ? a.top - h - GAP : s === "bottom" ? a.bottom + GAP : a.top + a.height / 2 - h / 2;
    x = Math.round(Math.min(Math.max(EDGE, x), vw - w - EDGE));
    y = Math.round(Math.min(Math.max(EDGE, y), vh - h - EDGE));
    setPos({ x, y, side: s });
  }, [open, side, label]);

  return (
    <>
      <span
        ref={anchor}
        className="ob-tip-anchor"
        onPointerEnter={(e) => e.pointerType === "mouse" && !disabled && show(delay)}
        onPointerLeave={hide}
        onFocus={(e) => !disabled && (e.target as HTMLElement).matches(":focus-visible") && show(0)}
        onBlur={hide}
      >
        {children}
      </span>
      {open &&
        createPortal(
          <div
            ref={tip}
            id={id}
            role="tooltip"
            className="ob-tip"
            data-side={pos?.side ?? side}
            style={{ left: pos?.x ?? -9999, top: pos?.y ?? -9999, visibility: pos ? "visible" : "hidden" }}
          >
            {label}
            {keys && <kbd className="ob-tip-keys">{keys}</kbd>}
          </div>,
          document.body,
        )}
    </>
  );
}
