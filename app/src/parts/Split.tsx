import { Moon } from "@obskure/ui";
import type { ReactNode } from "react";
import { useWindowSize } from "../lib/hooks";
import "./Split.css";

interface SplitProps {
  phase: number;
  shake?: number;
  children: ReactNode;
  /** Changes when the content changes, to replay the entrance. */
  stepKey?: string;
}

/** Onboarding and recovery: one thing at a time on the left, the moon on the right. */
export function Split({ phase, shake, children, stepKey }: SplitProps) {
  const { width, height } = useWindowSize();
  const roomy = width >= 1000 && height >= 680;
  return (
    <div className="split">
      <section className="split-main">
        <div className="split-content screen-enter" key={stepKey}>
          {children}
        </div>
      </section>
      <aside className="split-moon" aria-hidden>
        <Moon phase={phase} cells={roomy ? 140 : 120} scale={roomy ? 3 : 2} shade="var(--chamber)" duration={1100} shake={shake} />
      </aside>
    </div>
  );
}
