import type { Ref } from "react";

export interface ToggleProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  /** Accessible name. Show the visible label next to it yourself. */
  label: string;
  disabled?: boolean;
  id?: string;
  ref?: Ref<HTMLButtonElement>;
}

export function Toggle({ checked, onChange, label, disabled, id, ref }: ToggleProps) {
  return (
    <button
      ref={ref}
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      className="ob-toggle"
      onClick={() => onChange(!checked)}
    >
      <span className="ob-toggle-knob" />
    </button>
  );
}
