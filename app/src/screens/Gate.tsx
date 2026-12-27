import { CodeInput, Field, Icon, Moon, Resolve } from "@obskure/ui";
import { useRef, useState, type FormEvent } from "react";
import { api, type AppState } from "../lib/api";
import { errorText, isCode } from "../lib/errors";
import { countdown } from "../lib/format";
import { useNow, useWindowSize } from "../lib/hooks";
import { Recovery } from "./Recovery";
import "./Gate.css";

interface GateProps {
  state: AppState;
  /** The code was accepted: fill the moon before the vault appears. */
  opening: boolean;
}

type Busy = "idle" | "password" | "code";

/** The lock screen and the code step, around one moon. */
export function Gate({ state, opening }: GateProps) {
  const [recovering, setRecovering] = useState(false);
  const [busy, setBusy] = useState<Busy>("idle");
  const [shake, setShake] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  const [lastPhase, setLastPhase] = useState(state.phase);
  const leaving = useRef(false);
  const { height } = useWindowSize();

  if (state.phase !== lastPhase) {
    setLastPhase(state.phase);
    if (lastPhase === "code" && state.phase === "locked" && !leaving.current && !notice) setNotice("The code step timed out. Enter your password again.");
    leaving.current = false;
  }

  if (state.needsRecovery || recovering) {
    return <Recovery source="this" needsRecovery={state.needsRecovery} onBack={state.needsRecovery ? undefined : () => setRecovering(false)} />;
  }

  const phase = opening ? 1 : state.phase === "code" ? (busy === "code" ? 0.86 : 0.7) : busy === "password" ? 0.5 : 0;
  const duration = opening ? 700 : busy === "password" ? 2400 : state.phase === "locked" ? 520 : 900;
  const big = height >= 660;

  return (
    <div className="gate" data-phase={state.phase}>
      <Moon phase={phase} cells={big ? 128 : 110} scale={big ? 3 : 2} shade="var(--chamber)" duration={duration} shake={shake} label={state.phase === "code" ? "Vault half open" : "Vault locked"} className="gate-moon" />
      <div className="gate-form-slot">
        {state.phase === "code" || opening ? (
          <CodeForm
            key="code"
            opening={opening}
            onBusy={(b) => setBusy(b ? "code" : "idle")}
            onWrong={() => setShake((s) => s + 1)}
            onBack={() => {
              leaving.current = true;
              void api.lock();
            }}
            onReset={(text) => {
              leaving.current = true;
              setNotice(text);
            }}
          />
        ) : (
          <PasswordForm
            key="password"
            retryAt={state.retryAt}
            notice={notice}
            onBusy={(b) => {
              setBusy(b ? "password" : "idle");
              if (b) setNotice(null);
            }}
            onWrong={() => setShake((s) => s + 1)}
            onRecover={() => setRecovering(true)}
          />
        )}
      </div>
    </div>
  );
}

interface PasswordFormProps {
  retryAt: number | null;
  notice: string | null;
  onBusy: (busy: boolean) => void;
  onWrong: () => void;
  onRecover: () => void;
}

function PasswordForm({ retryAt, notice, onBusy, onWrong, onRecover }: PasswordFormProps) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [waitUntil, setWaitUntil] = useState<number | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const until = Math.max(retryAt ?? 0, waitUntil ?? 0);
  const now = useNow(250, until > Date.now());
  const throttled = until > now;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!password || busy || throttled) return;
    setBusy(true);
    setError(null);
    onBusy(true);
    try {
      await api.unlock({ password });
      setPassword("");
    } catch (err) {
      setBusy(false);
      onBusy(false);
      setPassword("");
      if (isCode(err, "throttled") && err.retryAt) setWaitUntil(err.retryAt);
      else setError(err);
      onWrong();
      requestAnimationFrame(() => input.current?.focus());
    }
  };

  const message = throttled ? `Too many tries. Try again in ${countdown(until - now)}.` : error ? errorText(error) : notice;

  return (
    <form className="gate-form" onSubmit={submit}>
      <Field
        ref={input}
        type="password"
        aria-label="Master password"
        placeholder="Master password"
        value={password}
        onChange={(e) => {
          setPassword(e.target.value);
          setError(null);
        }}
        disabled={busy || throttled}
        autoFocus
        error={error || throttled ? " " : null}
        className="gate-field"
        end={
          <button type="submit" className="gate-go" aria-label="Unlock" disabled={!password || busy || throttled}>
            <Icon name="arrow-right" size={18} />
          </button>
        }
      />
      <p className={error || throttled ? "gate-note gate-note-bad" : "gate-note"} role="status" aria-live="polite">
        {message ?? ""}
      </p>
      <button type="button" className="link gate-link" onClick={onRecover}>
        Use recovery key
      </button>
    </form>
  );
}

interface CodeFormProps {
  opening: boolean;
  onBusy: (busy: boolean) => void;
  onWrong: () => void;
  onBack: () => void;
  onReset: (notice: string) => void;
}

function CodeForm({ opening, onBusy, onWrong, onBack, onReset }: CodeFormProps) {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const submit = async (value: string) => {
    setBusy(true);
    setError(null);
    onBusy(true);
    try {
      await api.verifyCode({ code: value });
    } catch (err) {
      setBusy(false);
      onBusy(false);
      setCode("");
      onWrong();
      if (isCode(err, "wrong_code") && err.left === 0) onReset("Too many wrong codes. Enter your password again.");
      else if (isCode(err, "expired", "locked")) onReset("The code step timed out. Enter your password again.");
      else setError(err);
    }
  };

  return (
    <div className="gate-form">
      <Resolve as="h1" className="gate-title" text="Authenticator code" />
      <CodeInput value={code} onChange={(v) => (setCode(v), setError(null))} onComplete={submit} disabled={busy || opening} error={!!error} autoFocus />
      <p className="gate-note gate-note-bad" role="status" aria-live="polite">
        {error ? errorText(error) : ""}
      </p>
      <button type="button" className="link gate-link" onClick={onBack} disabled={busy || opening}>
        <Icon name="arrow-left" size={16} />
        Back
      </button>
    </div>
  );
}
