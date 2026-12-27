import { Button, Field, Icon, Resolve } from "@obskure/ui";
import { useState, type FormEvent } from "react";
import { api, type Enrollment } from "../lib/api";
import { errorText, isCode } from "../lib/errors";
import { Enroll } from "../parts/Enroll";
import { Split } from "../parts/Split";

interface RecoveryProps {
  /** "this": the vault already on this computer. "file": one picked from disk. */
  source: "this" | "file";
  needsRecovery?: boolean;
  onBack?: () => void;
}

const KEY_CHARS = 32;

/** Groups of four as you type. Crockford base32 reads I and L as 1 and O as 0. */
export function formatRecoveryKey(raw: string): string {
  const clean = raw
    .toUpperCase()
    .replace(/[IL]/g, "1")
    .replace(/O/g, "0")
    .replace(/[^0-9A-Z]/g, "")
    .slice(0, KEY_CHARS);
  return clean.replace(/(.{4})(?=.)/g, "$1 ");
}

export function Recovery({ source, needsRecovery, onBack }: RecoveryProps) {
  const [path, setPath] = useState<string | null>(null);
  const [password, setPassword] = useState("");
  const [key, setKey] = useState("");
  const [enrollment, setEnrollment] = useState<Enrollment | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [shake, setShake] = useState(0);
  const needsFile = source === "file" && !path;
  const keyLength = key.replace(/\s/g, "").length;

  const choose = async () => {
    setError(null);
    try {
      const picked = await api.pickVault();
      if (picked) setPath(picked);
    } catch (e) {
      setError(e);
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || needsFile || !password || keyLength !== KEY_CHARS) return;
    setBusy(true);
    setError(null);
    try {
      const next = await api.recoverBegin({ path: source === "file" ? path : null, password, recoveryKey: key.replace(/\s/g, "") });
      setPassword("");
      setKey("");
      setEnrollment(next);
    } catch (err) {
      setError(err);
      setShake((s) => s + 1);
    } finally {
      setBusy(false);
    }
  };

  if (enrollment) {
    return (
      <Split phase={0.7} stepKey="enroll">
        <Resolve as="h1" className="title" text="New authenticator" />
        <p className="lede step-lede">The old one stops working. Add this vault to your app again.</p>
        <Enroll enrollment={enrollment} onCode={(code) => api.recoverConfirm({ code })} />
      </Split>
    );
  }

  const fieldError = (code: "wrong_password" | "wrong_recovery_key") => (isCode(error, code) ? errorText(error) : null);
  const other = error && !isCode(error, "wrong_password", "wrong_recovery_key") ? errorText(error) : null;

  return (
    <Split phase={busy ? 0.45 : 0.12} shake={shake} stepKey="key">
      <Resolve as="h1" className="title" text="Recovery key" />
      <p className="lede step-lede">
        {needsRecovery ? "This vault was made on another computer. Open it with your master password and recovery key." : "Your master password and recovery key open the vault without the authenticator."}
      </p>
      <form className="stack" onSubmit={submit}>
        {source === "file" && (
          <div className="file-pick">
            {path ? (
              <>
                <Icon name="vault" size={18} />
                <span className="file-path mono" title={path}>
                  {path}
                </span>
                <Button size="sm" variant="quiet" onClick={choose}>
                  Change
                </Button>
              </>
            ) : (
              <Button icon="folder" onClick={choose}>
                Choose vault file
              </Button>
            )}
          </div>
        )}
        <Field
          label="Master password"
          type="password"
          value={password}
          onChange={(e) => (setPassword(e.target.value), setError(null))}
          disabled={busy || needsFile}
          error={fieldError("wrong_password")}
          autoFocus={source === "this"}
        />
        <Field
          label="Recovery key"
          mono
          value={key}
          placeholder="XXXX XXXX XXXX XXXX XXXX XXXX XXXX XXXX"
          onChange={(e) => (setKey(formatRecoveryKey(e.target.value)), setError(null))}
          disabled={busy || needsFile}
          error={fieldError("wrong_recovery_key")}
          hint={keyLength > 0 && keyLength < KEY_CHARS ? `${KEY_CHARS - keyLength} characters to go` : undefined}
        />
        {other && (
          <p className="error-text" role="alert">
            {other}
          </p>
        )}
        <div className="actions">
          <Button type="submit" variant="primary" busy={busy} disabled={needsFile || !password || keyLength !== KEY_CHARS}>
            Open vault
          </Button>
          {onBack && (
            <Button variant="quiet" onClick={onBack} disabled={busy}>
              Back
            </Button>
          )}
        </div>
      </form>
    </Split>
  );
}
