import { Moon } from "./MoonCanvas";
import { Resolve } from "./Resolve";

export interface LogoProps {
  /** Wordmark size in CSS px. */
  size?: number;
  /** Step the wordmark in from decay. */
  resolve?: boolean;
  delay?: number;
  /** Show the small moon before the wordmark. */
  moon?: boolean;
  /** Phase of that moon. */
  phase?: number;
  className?: string;
}

export function Logo({ size = 15, resolve = false, delay = 0, moon = true, phase = 0.62, className }: LogoProps) {
  const cells = Math.max(9, Math.round(size * 0.8));
  return (
    <span className={className ? `ob-logo ${className}` : "ob-logo"} style={{ fontSize: size }} role="img" aria-label="Obskure">
      {moon && <Moon phase={phase} cells={cells} scale={1} shade="var(--lift)" duration={0} />}
      {resolve ? <Resolve text="obskure" delay={delay} className="ob-logo-word" /> : <span className="ob-logo-word">obskure</span>}
    </span>
  );
}
