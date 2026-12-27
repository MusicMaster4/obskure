/** A new password from the app's generator, shown in colour so 0 O l 1 never look alike. */
import { Button, IconButton, PasswordText, Toggle, useToast } from "@obskure/ui";
import { useCallback, useEffect, useState } from "react";
import { useKeys } from "../hooks";
import type { Worker } from "../worker";

const MIN = 12;
const MAX = 64;

export function Generator({ worker, tab, onBack }: { worker: Worker; tab: number | null | undefined; onBack(): void }) {
  const toast = useToast();
  const [length, setLength] = useState(20);
  const [symbols, setSymbols] = useState(true);
  const [value, setValue] = useState<string | null>(null);

  const make = useCallback(() => {
    worker
      .request({ t: "generate", length, symbols })
      .then((r) => setValue(r.password))
      .catch(() => toast.show({ text: "Obskure did not answer", tone: "bad" }));
  }, [worker, length, symbols, toast]);

  useEffect(make, [make]);

  const copy = async () => {
    if (!value) return;
    try {
      await navigator.clipboard.writeText(value);
      toast.show({ text: "Copied", tone: "good" });
    } catch {
      toast.show({ text: "Could not copy", tone: "bad" });
    }
  };

  const fill = async () => {
    if (!value || tab == null) return;
    try {
      await worker.request({ t: "fill-new", tabId: tab, password: value });
      window.close();
    } catch {
      toast.show({ text: "No new password field on this page", tone: "bad" });
    }
  };

  useKeys(
    (e) => {
      if (e.key === "Escape") {
        onBack();
        return true;
      }
      if (e.ctrlKey && e.key.toLowerCase() === "c" && !window.getSelection()?.toString()) {
        void copy();
        return true;
      }
      return false;
    },
    [value],
  );

  return (
    <div className="pp-gen">
      <header className="pp-top">
        <IconButton icon="arrow-left" label="Back" keys="Esc" onClick={onBack} side="right" />
        <h1 className="pp-gen-title">Generator</h1>
      </header>

      <div className="pp-gen-box">
        <output className="pp-gen-value" aria-live="polite">
          {value ? <PasswordText value={value} /> : "\u00a0"}
        </output>
        <IconButton icon="refresh" label="New password" onClick={make} side="left" />
      </div>

      <div className="pp-gen-rows">
        <label className="pp-gen-row">
          <span>Length</span>
          <span className="pp-range">
            <span className="pp-range-fill" style={{ width: `calc(${(length - MIN) / (MAX - MIN)} * (100% - 16px) + 8px)` }} />
            <input type="range" min={MIN} max={MAX} value={length} onChange={(e) => setLength(Number(e.currentTarget.value))} aria-label="Length" />
          </span>
          <span className="pp-gen-num">{length}</span>
        </label>
        <div className="pp-gen-row">
          <span id="pp-symbols">Symbols</span>
          <Toggle checked={symbols} onChange={setSymbols} label="Symbols" />
        </div>
      </div>

      <footer className="pp-gen-actions">
        <Button variant="secondary" icon="copy" onClick={() => void copy()}>
          Copy
        </Button>
        <Button variant="primary" onClick={() => void fill()} disabled={tab == null}>
          Fill
        </Button>
      </footer>
    </div>
  );
}
