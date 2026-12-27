import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";
import { CodePrompt } from "../parts/CodePrompt";
import { Cancelled, isCode } from "./errors";

/** `why` is the line in the prompt, for actions that are not about a secret. */
type Guard = <T>(action: () => Promise<T>, why?: string) => Promise<T>;

const Context = createContext<Guard | null>(null);

/**
 * Wraps a command that may reject with `code_required`: asks for the
 * authenticator code once, confirms it, then runs the original action again.
 * Several actions waiting at the same time share one prompt.
 */
export function GuardProvider({ children }: { children: ReactNode }) {
  const [asking, setAsking] = useState<string | null>(null);
  const waiting = useRef<{ promise: Promise<void>; resolve: () => void; reject: (e: unknown) => void } | null>(null);

  const ask = useCallback((why: string) => {
    if (!waiting.current) {
      let resolve!: () => void;
      let reject!: (e: unknown) => void;
      const promise = new Promise<void>((res, rej) => {
        resolve = res;
        reject = rej;
      });
      waiting.current = { promise, resolve, reject };
      setAsking(why);
    }
    return waiting.current.promise;
  }, []);

  const settle = useCallback((ok: boolean) => {
    const w = waiting.current;
    waiting.current = null;
    setAsking(null);
    if (ok) w?.resolve();
    else w?.reject(new Cancelled());
  }, []);

  const guard = useCallback<Guard>(
    async (action, why = "Needed again for this secret.") => {
      for (let attempt = 0; ; attempt += 1) {
        try {
          return await action();
        } catch (e) {
          if (!isCode(e, "code_required") || attempt >= 2) throw e;
          await ask(why);
        }
      }
    },
    [ask],
  );

  const value = useMemo(() => guard, [guard]);
  return (
    <Context.Provider value={value}>
      {children}
      {asking !== null && <CodePrompt why={asking} onDone={() => settle(true)} onCancel={() => settle(false)} />}
    </Context.Provider>
  );
}

export function useGuard(): Guard {
  const g = useContext(Context);
  if (!g) throw new Error("useGuard needs a GuardProvider");
  return g;
}
