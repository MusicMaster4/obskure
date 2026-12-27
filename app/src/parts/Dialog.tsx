import { useEffect, useId, useRef, type ReactNode } from "react";
import "./Dialog.css";

interface DialogProps {
  title: string;
  onClose: () => void;
  children: ReactNode;
  /** Wider card for content like a QR code. */
  wide?: boolean;
  /** Where focus starts. "card" when no button should be one Enter away. */
  initialFocus?: "first" | "card";
}

/** A modal card. Traps focus, closes on Escape and gives focus back on close. */
export function Dialog({ title, onClose, children, wide, initialFocus = "first" }: DialogProps) {
  const card = useRef<HTMLDivElement>(null);
  const id = useId();
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const el = card.current;
    const first = initialFocus === "first" ? el?.querySelector<HTMLElement>("input, button:not([disabled])") : null;
    (first ?? el)?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        e.preventDefault();
        close.current();
      }
      if (e.key !== "Tab" || !el) return;
      const items = [...el.querySelectorAll<HTMLElement>("input:not([disabled]), button:not([disabled]), [tabindex]:not([tabindex='-1'])")];
      if (!items.length) return;
      const a = items[0]!;
      const z = items[items.length - 1]!;
      if (e.shiftKey && document.activeElement === a) {
        e.preventDefault();
        z.focus();
      } else if (!e.shiftKey && document.activeElement === z) {
        e.preventDefault();
        a.focus();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      before?.focus?.();
    };
  }, []);

  return (
    <div className="scrim" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={card} className={wide ? "dialog dialog-wide" : "dialog"} role="dialog" aria-modal="true" aria-labelledby={id} tabIndex={-1}>
        <h2 className="dialog-title" id={id}>
          {title}
        </h2>
        {children}
      </div>
    </div>
  );
}
