import { Button, Field, Resolve, useToast } from "@obskure/ui";
import { useState, type FormEvent } from "react";
import { api, type RecoveryKey } from "../lib/api";
import { errorText, isCode } from "../lib/errors";
import { RecoveryGroups } from "../parts/RecoveryGroups";

const clean = (s: string) => s.toUpperCase().replace(/[^0-9A-Z]/g, "").slice(0, 4);

export function RecoveryKeyStep({ recovery }: { recovery: RecoveryKey }) {
  const toast = useToast();
  const [checking, setChecking] = useState(false);
  const [answers, setAnswers] = useState<[string, string]>(["", ""]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [a, b] = recovery.ask;

  const copy = async () => {
    try {
      await api.copyText({ value: recovery.groups.join("-") });
      toast.show({ text: "Copied. Paste it somewhere safe, then clear it.", tone: "good" });
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  const print = async () => {
    try {
      await api.printRecoveryKey({ groups: recovery.groups });
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || answers.some((x) => x.length !== 4)) return;
    setBusy(true);
    setError(null);
    try {
      await api.setupFinish({ answers });
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };

  if (!checking) {
    return (
      <>
        <Resolve as="h1" className="title" text="Recovery key" />
        <p className="lede step-lede">With your master password, it opens the vault on a new computer or after losing your phone. Keep it offline.</p>
        <RecoveryGroups groups={recovery.groups} />
        <div className="actions">
          <Button variant="primary" onClick={() => setChecking(true)}>
            I saved it
          </Button>
          <Button variant="quiet" icon="copy" onClick={() => void copy()}>
            Copy
          </Button>
          <Button variant="quiet" icon="printer" onClick={() => void print()}>
            Print
          </Button>
        </div>
      </>
    );
  }

  return (
    <>
      <Resolve as="h1" className="title" text="Check the key" />
      <p className="lede step-lede">Type two groups from your copy.</p>
      <form className="stack" onSubmit={submit}>
        <div className="answer-row">
          {[a, b].map((n, i) => (
            <Field
              key={n}
              label={`Group ${n + 1}`}
              mono
              className="answer"
              value={answers[i]}
              maxLength={4}
              autoFocus={i === 0}
              disabled={busy}
              onChange={(e) => {
                const next: [string, string] = [...answers];
                next[i] = clean(e.target.value);
                setAnswers(next);
                setError(null);
              }}
            />
          ))}
        </div>
        <p className="error-text" role="alert">
          {error ? (isCode(error, "wrong_answer") ? "Those groups don't match your key." : errorText(error)) : ""}
        </p>
        <div className="actions">
          <Button type="submit" variant="primary" busy={busy} disabled={answers.some((x) => x.length !== 4)}>
            Create vault
          </Button>
          <Button variant="quiet" onClick={() => setChecking(false)} disabled={busy}>
            Show key again
          </Button>
        </div>
      </form>
    </>
  );
}
