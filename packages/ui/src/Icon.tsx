import type { CSSProperties } from "react";
import { ICONS, type IconName } from "./icons";

export interface IconProps {
  name: IconName;
  /** CSS pixels. The grid is 20. */
  size?: number;
  /** Stroke width in grid units. */
  stroke?: number;
  className?: string;
  style?: CSSProperties;
}

export function Icon({ name, size = 20, stroke = 1.5, className, style }: IconProps) {
  return (
    <svg
      className={className ? `ob-icon ${className}` : "ob-icon"}
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={stroke}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
      focusable="false"
      style={style}
    >
      {ICONS[name].map((part, i) => (
        <path key={i} d={part.d} fill={"fill" in part && part.fill ? "currentColor" : undefined} stroke={"fill" in part && part.fill ? "none" : undefined} />
      ))}
    </svg>
  );
}
