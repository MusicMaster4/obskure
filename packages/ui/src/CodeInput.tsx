import { useEffect, useRef, useState, type Ref } from "react";
import { useReducedMotion } from "./motion";

export interface CodeInputProps {
  value: string;
  onChange: (value: string) => void;
  /** Called once when the sixth digit arrives. */
  onComplete?: (code: string) => void;
  disabled?: boolean;
  /** Marks the boxes as wrong. Turning it on shakes them once. */
  error?: boolean;
  autoFocus?: boolean;
  /** Accessible name. */
  label?: string;
  ref?: Ref<HTMLInputElement>;
}

export const CODE_LENGTH = 6;

/** One real input under six drawn boxes, so typing, paste and autofill all work. */
export function CodeInput({ value, onChange, onComplete, disabled, error, autoFocus, label = "Authenticator code", ref }: CodeInputProps) {
  const input = useRef<HTMLInputElement | null>(null);
  const boxes = useRef<HTMLDivElement>(null);
  const [focused, setFocused] = useState(false);
  const reduced = useReducedMotion();
  const digits = value.replace(/\D/g, "").slice(0, CODE_LENGTH);

  const setRefs = (el: HTMLInputElement | null) => {
    input.current = el;
    if (typeof ref === "function") ref(el);
    else if (ref) ref.current = el;
  };

  useEffect(() => {
    if (!error || reduced) return;
    const anim = boxes.current?.animate(
      [0, -6, 5, -3, 2, 0].map((x) => ({ transform: `translateX(${x}px)` })),
      { duration: 360, easing: "ease-out" },
    );
    return () => anim?.cancel();
  }, [error, reduced]);

  const update = (raw: string) => {
    const next = raw.replace(/\D/g, "").slice(0, CODE_LENGTH);
    if (next === digits) return;
    onChange(next);
    if (next.length === CODE_LENGTH) onComplete?.(next);
  };

  const keepCaretAtEnd = () => {
    const el = input.current;
    if (el && (el.selectionStart !== el.value.length || el.selectionEnd !== el.value.length)) {
      el.setSelectionRange(el.value.length, el.value.length);
    }
  };

  const active = focused && !disabled ? Math.min(digits.length, CODE_LENGTH - 1) : -1;

  return (
    <div className={["ob-code", error && "ob-invalid", disabled && "ob-disabled"].filter(Boolean).join(" ")}>
      <div className="ob-code-boxes" ref={boxes} aria-hidden>
        {Array.from({ length: CODE_LENGTH }, (_, i) => (
          <div key={i} className={["ob-code-box", i === active && "ob-active", digits[i] && "ob-filled"].filter(Boolean).join(" ")}>
            {digits[i] ?? ""}
            {i === active && !digits[i] && <span className="ob-code-caret" />}
          </div>
        ))}
      </div>
      <input
        ref={setRefs}
        className="ob-code-input"
        value={digits}
        onChange={(e) => update(e.target.value)}
        onSelect={keepCaretAtEnd}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        inputMode="numeric"
        autoComplete="one-time-code"
        pattern="[0-9]*"
        maxLength={CODE_LENGTH}
        disabled={disabled}
        autoFocus={autoFocus}
        aria-label={label}
        aria-invalid={error || undefined}
        spellCheck={false}
      />
    </div>
  );
}
