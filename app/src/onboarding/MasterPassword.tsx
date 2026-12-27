import { Button, Field, IconButton, Resolve, StrengthMeter } from "@obskure/ui";
import { useEffect, useState, type FormEvent } from "react";
import { api, type Enrollment, type Strength } from "../lib/api";
import { errorText } from "../lib/errors";
import { useDebounced } from "../lib/hooks";

interface MasterPasswordProps {
  onBack: () => void;
  onDone: (enrollment: Enrollment) => void;
}

export function MasterPassword({ onBack, onDone }: MasterPasswordProps) {
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [visible, setVisible] = useState(false);
  const [strength, setStrength] = useState<Strength | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const checked = useDebounced(password, 120);

  useEffect(() => {
    if (!checked) {
      setStrength(null);
      return;
    }
    let live = true;
    api.strength({ password: checked }).then(
      (s) => live && setStrength(s),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [checked]);

  const suggest = async () => {
    const g = await api.generate({ options: { mode: "words", words: 5, separator: "-", upper: false, digits: false, symbols: false, readable: true, length: 24 } });
    setPassword(g.value);
    setAgain(g.value);
    setVisible(true);
    setError(null);
  };

  const fresh = checked === password;
  const strongEnough = fresh && !!strength && strength.score >= 3;
  const mismatch = again.length > 0 && again !== password && (again.length >= password.length || !password.startsWith(again));
  const ready = strongEnough && again === password;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      const enrollment = await api.setupBegin({ password });
      setPassword("");
      setAgain("");
      onDone(enrollment);
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };

  return (
    <>
      <Resolve as="h1" className="title" text="Master password" />
      <p className="lede step-lede">It can't be reset. Without it, the vault stays closed.</p>
      <form className="stack" onSubmit={submit}>
        <Field
          label="Master password"
          type={visible ? "text" : "password"}
          mono={visible}
          value={password}
          onChange={(e) => (setPassword(e.target.value), setError(null))}
          autoFocus
          disabled={busy}
          end={<IconButton size="sm" icon={visible ? "eye-off" : "eye"} label={visible ? "Hide" : "Show"} onClick={() => setVisible((v) => !v)} />}
        />
        <div className="strength-row">
          <StrengthMeter score={password ? (strength?.score ?? null) : null} text={password ? strength?.crackTime : undefined} />
          {password && strength?.hint && strength.score < 3 && <span className="strength-hint">{strength.hint}</span>}
        </div>
        <Field
          label="Repeat it"
          type={visible ? "text" : "password"}
          mono={visible}
          value={again}
          onChange={(e) => setAgain(e.target.value)}
          disabled={busy}
          error={mismatch ? "Doesn't match." : null}
        />
        {error ? (
          <p className="error-text" role="alert">
            {errorText(error)}
          </p>
        ) : null}
        <div className="actions">
          <Button type="submit" variant="primary" disabled={!ready} busy={busy}>
            Continue
          </Button>
          <Button variant="quiet" icon="refresh" onClick={() => void suggest()} disabled={busy}>
            Suggest one
          </Button>
          <button type="button" className="link actions-end" onClick={onBack} disabled={busy}>
            Back
          </button>
        </div>
      </form>
    </>
  );
}
