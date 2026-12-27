import { Field } from "@obskure/ui";
import { useEffect, useId, useState } from "react";
import { Cancelled, errorText, isCode } from "../lib/errors";
import type { Patch } from "./Settings";
import { SettingRow } from "./Row";

const HINT = "Offered when you create an account.";
export const EMAIL_MAX = 254;

/** What is wrong with an address, in words. Null when it can be saved; "" clears it. */
export function emailProblem(email: string): string | null {
  if (!email) return null;
  if (email.length > EMAIL_MAX) return `Too long: ${EMAIL_MAX} characters at most.`;
  if (/\s/.test(email)) return "No spaces in an email address.";
  if (!/^[^@]+@[^@]+$/.test(email)) return "Use the full address, like you@example.com.";
  return null;
}

/** Saved when the field is left or on Enter. Esc puts the saved one back. */
export function DefaultEmail({ value, patch }: { value: string; patch: Patch }) {
  const [draft, setDraft] = useState(value);
  const [seen, setSeen] = useState(value);
  const [problem, setProblem] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);
  const hintId = useId();

  // A change from elsewhere replaces the field unless it is being edited.
  if (value !== seen) {
    setSeen(value);
    if (draft === seen) setDraft(value);
  }

  useEffect(() => {
    if (!saved) return;
    const t = window.setTimeout(() => setSaved(false), 1800);
    return () => window.clearTimeout(t);
  }, [saved]);

  const commit = async () => {
    if (busy) return;
    const next = draft.trim();
    if (next !== draft) setDraft(next);
    if (next === value) return setProblem(null);
    const wrong = emailProblem(next);
    if (wrong) return setProblem(wrong);
    setBusy(true);
    try {
      await patch({ defaultEmail: next });
      setProblem(null);
      setSaved(true);
    } catch (e) {
      if (e instanceof Cancelled) return;
      setProblem(isCode(e, "invalid") ? "Use the full address, like you@example.com." : errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const hint = problem ? (
    <span className="srow-hint-bad" id={hintId} role="alert">
      {problem}
    </span>
  ) : saved ? (
    <span className="srow-hint-good" id={hintId} role="status">
      {draft ? "Saved." : "Removed."}
    </span>
  ) : (
    <span id={hintId}>{HINT}</span>
  );

  return (
    <SettingRow title="Default email" hint={hint}>
      <Field
        className={problem ? "srow-input is-invalid" : "srow-input"}
        aria-label="Default email"
        aria-describedby={hintId}
        aria-invalid={problem ? true : undefined}
        inputMode="email"
        placeholder="you@example.com"
        value={draft}
        aria-busy={busy || undefined}
        onChange={(e) => {
          setDraft(e.target.value);
          setSaved(false);
          if (problem) setProblem(null);
        }}
        onBlur={() => void commit()}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            void commit();
          } else if (e.key === "Escape" && draft !== value) {
            e.preventDefault();
            e.stopPropagation();
            setDraft(value);
            setProblem(null);
          }
        }}
      />
    </SettingRow>
  );
}
