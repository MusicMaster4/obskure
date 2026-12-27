import type { ReactNode } from "react";

interface SettingRowProps {
  title: string;
  hint?: ReactNode;
  children?: ReactNode;
  /** Content that opens under the row, like a form. */
  below?: ReactNode;
}

export function SettingRow({ title, hint, children, below }: SettingRowProps) {
  return (
    <div className={below ? "srow is-open" : "srow"}>
      <div className="srow-main">
        <div className="srow-text">
          <span className="srow-title">{title}</span>
          {hint && <span className="srow-hint">{hint}</span>}
        </div>
        <div className="srow-control">{children}</div>
      </div>
      {below && <div className="srow-below">{below}</div>}
    </div>
  );
}

export function SettingGroup({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <section className="sgroup">
      {title && <h2 className="sgroup-title">{title}</h2>}
      <div className="sgroup-rows">{children}</div>
    </section>
  );
}
