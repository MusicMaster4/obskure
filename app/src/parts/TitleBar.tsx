import { Icon, Logo } from "@obskure/ui";
import { useEffect, useState, type ReactNode } from "react";
import { native, watchMaximized, windowControl } from "../lib/platform";
import "./TitleBar.css";

export function TitleBar({ children }: { children?: ReactNode }) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    let off: (() => void) | null = null;
    let gone = false;
    void watchMaximized(setMaximized).then((u) => (gone ? u() : (off = u)));
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar-mark" data-tauri-drag-region>
        <Logo size={15} />
      </div>
      <div className="titlebar-space" data-tauri-drag-region />
      {children}
      <div className="titlebar-controls" data-native={native || undefined}>
        <button type="button" className="win-btn" aria-label="Minimize" tabIndex={-1} onClick={() => void windowControl("minimize")}>
          <Icon name="win-min" size={14} stroke={1} />
        </button>
        <button type="button" className="win-btn" aria-label={maximized ? "Restore" : "Maximize"} tabIndex={-1} onClick={() => void windowControl("toggleMaximize")}>
          <Icon name={maximized ? "win-restore" : "win-max"} size={14} stroke={1} />
        </button>
        <button type="button" className="win-btn win-close" aria-label="Close" tabIndex={-1} onClick={() => void windowControl("close")}>
          <Icon name="win-close" size={14} stroke={1} />
        </button>
      </div>
    </header>
  );
}
