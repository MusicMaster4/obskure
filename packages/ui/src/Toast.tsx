import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Icon } from "./Icon";

export type ToastTone = "default" | "good" | "bad";

export interface ToastInput {
  text: string;
  tone?: ToastTone;
  /** One action, usually "Undo". Running it closes the toast. */
  action?: { label: string; run: () => void };
  /** ms before it leaves. Defaults to 6 s with an action, 3.2 s without. */
  duration?: number;
}

export interface ToastItem extends ToastInput {
  id: number;
}

export interface ToastApi {
  show: (toast: ToastInput) => number;
  dismiss: (id: number) => void;
}

const Context = createContext<ToastApi | null>(null);

export function useToast(): ToastApi {
  const api = useContext(Context);
  if (!api) throw new Error("useToast needs a ToastProvider");
  return api;
}

export function ToastProvider({ children, max = 3 }: { children: ReactNode; max?: number }) {
  const [items, setItems] = useState<ToastItem[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => setItems((all) => all.filter((t) => t.id !== id)), []);
  const show = useCallback(
    (toast: ToastInput) => {
      const id = nextId.current++;
      setItems((all) => [...all, { ...toast, id }].slice(-max));
      return id;
    },
    [max],
  );
  const api = useMemo(() => ({ show, dismiss }), [show, dismiss]);

  return (
    <Context.Provider value={api}>
      {children}
      <div className="ob-toasts" role="region" aria-label="Notifications">
        {items.map((t) => (
          <Toast key={t.id} {...t} onClose={() => dismiss(t.id)} />
        ))}
      </div>
    </Context.Provider>
  );
}

export interface ToastProps extends ToastInput {
  onClose: () => void;
}

export function Toast({ text, tone = "default", action, duration, onClose }: ToastProps) {
  const ms = duration ?? (action ? 6000 : 3200);
  const [paused, setPaused] = useState(false);
  const left = useRef(ms);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });

  useEffect(() => {
    if (paused) return;
    const started = Date.now();
    const timer = window.setTimeout(() => close.current(), left.current);
    return () => {
      window.clearTimeout(timer);
      left.current -= Date.now() - started;
    };
  }, [paused]);

  return (
    <div
      className="ob-toast"
      data-tone={tone}
      role={tone === "bad" ? "alert" : "status"}
      onPointerEnter={() => setPaused(true)}
      onPointerLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={() => setPaused(false)}
    >
      {tone !== "default" && <Icon name={tone === "good" ? "check" : "warning"} size={16} className="ob-toast-icon" />}
      <span className="ob-toast-text">{text}</span>
      {action && (
        <button
          type="button"
          className="ob-toast-action"
          onClick={() => {
            action.run();
            onClose();
          }}
        >
          {action.label}
        </button>
      )}
      <button type="button" className="ob-toast-close" aria-label="Dismiss" onClick={onClose}>
        <Icon name="close" size={14} />
      </button>
      {action && <span className="ob-toast-time" style={{ animationDuration: `${ms}ms`, animationPlayState: paused ? "paused" : "running" }} />}
    </div>
  );
}
