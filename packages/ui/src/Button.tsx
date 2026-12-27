import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import { Icon } from "./Icon";
import type { IconName } from "./icons";
import { Tooltip, type Side } from "./Tooltip";

export type ButtonVariant = "primary" | "secondary" | "quiet" | "danger";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** One primary per screen. */
  variant?: ButtonVariant;
  size?: "md" | "sm";
  icon?: IconName;
  /** Shows work in progress and blocks clicks. */
  busy?: boolean;
  ref?: Ref<HTMLButtonElement>;
  children?: ReactNode;
}

const cx = (...names: Array<string | false | null | undefined>) => names.filter(Boolean).join(" ");

export function Button({ variant = "secondary", size = "md", icon, busy, disabled, className, children, type = "button", ...rest }: ButtonProps) {
  return (
    <button
      {...rest}
      type={type}
      className={cx("ob-btn", `ob-btn-${variant}`, size === "sm" && "ob-btn-sm", busy && "ob-busy", className)}
      disabled={disabled || busy}
      aria-busy={busy || undefined}
    >
      {icon && <Icon name={icon} size={size === "sm" ? 16 : 18} />}
      {children !== undefined && <span className="ob-btn-label">{children}</span>}
    </button>
  );
}

export interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
  icon: IconName;
  /** Accessible name and tooltip. */
  label: string;
  /** Shortcut shown in the tooltip. */
  keys?: string;
  size?: "md" | "sm";
  /** Pressed or selected look. */
  active?: boolean;
  tone?: "default" | "bad";
  /** Set false where the label is already visible nearby. */
  tooltip?: boolean;
  side?: Side;
  ref?: Ref<HTMLButtonElement>;
}

export function IconButton({ icon, label, keys, size = "md", active, tone = "default", tooltip = true, side, className, type = "button", ...rest }: IconButtonProps) {
  const button = (
    <button
      {...rest}
      type={type}
      aria-label={label}
      className={cx("ob-icon-btn", size === "sm" && "ob-icon-btn-sm", active && "ob-active", tone === "bad" && "ob-tone-bad", className)}
    >
      <Icon name={icon} size={size === "sm" ? 16 : 18} />
    </button>
  );
  if (!tooltip) return button;
  return (
    <Tooltip label={label} keys={keys} side={side} disabled={rest.disabled}>
      {button}
    </Tooltip>
  );
}
