import { useEffect, useState, type CSSProperties, type ElementType } from "react";
import { useReducedMotion } from "./motion";

export interface ResolveProps {
  text: string;
  as?: ElementType;
  /** Set false to hold the text at full decay. */
  play?: boolean;
  /** Wait before the first step, ms. */
  delay?: number;
  /** Time per grade of decay, ms. */
  step?: number;
  className?: string;
  style?: CSSProperties;
  id?: string;
}

const GRADES = ["var(--display-100)", "var(--display-70)", "var(--display-35)", "var(--display)"] as const;

/** Redaction text that steps from nearly gone to crisp, about 70 ms a grade. */
export function Resolve({ text, as: Tag = "span", play = true, delay = 0, step = 70, className, style, id }: ResolveProps) {
  const reduced = useReducedMotion();
  const [grade, setGrade] = useState(reduced ? 3 : 0);

  useEffect(() => {
    if (reduced) {
      setGrade(3);
      return;
    }
    setGrade(0);
    if (!play) return;
    const timers = [1, 2, 3].map((g) => window.setTimeout(() => setGrade(g), delay + g * step));
    return () => timers.forEach((t) => window.clearTimeout(t));
  }, [text, play, delay, step, reduced]);

  return (
    <Tag id={id} className={className ? `ob-resolve ${className}` : "ob-resolve"} style={{ ...style, fontFamily: GRADES[grade] }}>
      {text}
    </Tag>
  );
}
