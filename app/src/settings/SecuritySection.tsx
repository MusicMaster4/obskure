import { Button, CodeInput, Field, StrengthMeter, useToast } from "@obskure/ui";
import { useEffect, useState, type FormEvent } from "react";
import { api, type AppState, type Enrollment, type Settings, type Strength } from "../lib/api";
import { errorText } from "../lib/errors";
import { useDebounced, useEscape } from "../lib/hooks";
import { Enroll } from "../parts/Enroll";
import { RecoveryGroups } from "../parts/RecoveryGroups";
import { Select } from "../parts/Select";
import { useSettingError, type Patch } from "./Settings";
import { PhoneSection } from "./PhoneSection";
import { SettingGroup, SettingRow } from "./Row";

interface Props {
  state: AppState;
  settings: Settings;
  patch: Patch;
}

const LOCK = [1, 5, 10, 15, 30, 60, 120, 240].map((m) => ({ value: m, label: m < 60 ? `${m} min` : `${m / 60} h` }));
const CLIP = [10, 20, 30, 45, 60, 90, 120, 0].map((s) => ({ value: s, label: s ? `${s} s` : "Never" }));
const CODE: Array<{ value: Settings["codeForSecrets"]; label: string }> = [
  { value: "always", label: "Every time" },
  { value: "five_minutes", label: "After 5 min" },
  { value: "unlock_only", label: "Only to unlock" },
];

type Open = "master" | "authenticator" | "recovery" | null;

export function SecuritySection({ state, settings, patch }: Props) {
  const toast = useToast();
  const [open, setOpen] = useState<Open>(null);
  const failed = useSettingError();
  const save = (p: Partial<Settings>) => patch(p).catch(failed);
  const toggle = (which: Exclude<Open, null>) => setOpen((o) => (o === which ? null : which));
  useEscape(open !== null, () => setOpen(null));

  return (
    <>
      <SettingGroup title="Locking">
        {state.trustedUntil ? (
          <SettingRow title="Trusted PC" hint={`Until ${new Date(state.trustedUntil).toLocaleDateString("en", { month: "short", day: "numeric" })}. Lock now ends access.`}>
            {!state.phoneLinked && <Button size="sm" onClick={() => void api.lock().catch(failed)}>Lock now</Button>}
          </SettingRow>
        ) : (
          <SettingRow title="Lock after" hint="Without keyboard or mouse input to Windows.">
            <Select label="Lock after" value={settings.autoLockMinutes} options={LOCK} onChange={(v) => void save({ autoLockMinutes: v })} />
          </SettingRow>
        )}
        <SettingRow title="Ask for the code again" hint="Before showing or copying a secret.">
          <div className="segmented segmented-sm" role="radiogroup" aria-label="Ask for the code again">
            {CODE.map((c) => (
              <button key={c.value} type="button" role="radio" aria-checked={settings.codeForSecrets === c.value} className={settings.codeForSecrets === c.value ? "is-on" : undefined} onClick={() => void save({ codeForSecrets: c.value })}>
                {c.label}
              </button>
            ))}
          </div>
        </SettingRow>
        <SettingRow title="Clear the clipboard after" hint="Only if it still holds what Obskure copied.">
          <Select label="Clear the clipboard after" value={settings.clipboardSeconds} options={CLIP} onChange={(v) => void save({ clipboardSeconds: v })} />
        </SettingRow>
      </SettingGroup>

      <PhoneSection linked={state.phoneLinked} pending={state.phoneLockPending} />
      <SettingGroup title="Keys">
        <SettingRow title="This computer" hint={state.sealedBy === "tpm" ? "The device key is sealed in the TPM chip." : "No TPM found. The device key is sealed by your Windows account."}>
          <span className="pill">{state.sealedBy === "tpm" ? "TPM" : "Windows"}</span>
        </SettingRow>
        <SettingRow
          title="Master password"
          hint="Changing it also replaces the vault key."
          below={open === "master" ? <ChangeMaster onDone={() => (setOpen(null), toast.show({ text: "Master password changed", tone: "good" }))} onCancel={() => setOpen(null)} /> : undefined}
        >
          <Button size="sm" onClick={() => toggle("master")} aria-expanded={open === "master"}>
            {open === "master" ? "Cancel" : "Change"}
          </Button>
        </SettingRow>
        <SettingRow
          title="Authenticator"
          hint="For a new phone. The old app stops working."
          below={open === "authenticator" ? <ResetAuthenticator onDone={() => (setOpen(null), toast.show({ text: "Authenticator replaced", tone: "good" }))} /> : undefined}
        >
          <Button size="sm" onClick={() => toggle("authenticator")} aria-expanded={open === "authenticator"}>
            {open === "authenticator" ? "Cancel" : "Replace"}
          </Button>
        </SettingRow>
        <SettingRow title="Recovery key" hint="Replace it if someone may have seen it. The old one stops working." below={open === "recovery" ? <NewRecoveryKey onDone={() => setOpen(null)} /> : undefined}>
          <Button size="sm" onClick={() => toggle("recovery")} aria-expanded={open === "recovery"}>
            {open === "recovery" ? "Close" : "Replace"}
          </Button>
        </SettingRow>
      </SettingGroup>
    </>
  );
}

function useStrength(password: string): Strength | null {
  const [strength, setStrength] = useState<Strength | null>(null);
  const checked = useDebounced(password, 120);
  useEffect(() => {
    if (!checked) return setStrength(null);
    let live = true;
    api.strength({ password: checked }).then((s) => live && setStrength(s), () => {});
    return () => {
      live = false;
    };
  }, [checked]);
  return checked === password ? strength : null;
}

function ChangeMaster({ onDone, onCancel }: { onDone: () => void; onCancel: () => void }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const strength = useStrength(next);
  const ready = !!current && !!strength && strength.score >= 3 && next === again && code.length === 6;

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      await api.changeMaster({ current, next, code });
      onDone();
    } catch (err) {
      setError(err);
      setCode("");
      setBusy(false);
    }
  };

  return (
    <form className="sform" onSubmit={submit}>
      <Field label="Current password" type="password" value={current} onChange={(e) => setCurrent(e.target.value)} autoFocus disabled={busy} />
      <Field label="New password" type="password" value={next} onChange={(e) => setNext(e.target.value)} disabled={busy} />
      <StrengthMeter score={next ? (strength?.score ?? null) : null} text={next ? strength?.crackTime : undefined} />
      <Field label="Repeat the new one" type="password" value={again} onChange={(e) => setAgain(e.target.value)} disabled={busy} error={again && again !== next && again.length >= next.length ? "Doesn't match." : null} />
      <div className="ob-field">
        <span className="ob-field-label">Authenticator code</span>
        <CodeInput value={code} onChange={setCode} disabled={busy} error={!!error} />
      </div>
      {error ? <p className="error-text" role="alert">{errorText(error)}</p> : null}
      <div className="actions">
        <Button type="submit" variant="primary" busy={busy} disabled={!ready}>
          Change password
        </Button>
        <Button variant="quiet" onClick={onCancel} disabled={busy}>
          Cancel
        </Button>
      </div>
    </form>
  );
}

function ResetAuthenticator({ onDone }: { onDone: () => void }) {
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [enrollment, setEnrollment] = useState<Enrollment | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ready = !!password && code.length === 6;

  const begin = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      setEnrollment(await api.resetAuthenticatorBegin({ password, code }));
      setPassword("");
      setCode("");
    } catch (err) {
      setError(err);
      setCode("");
    } finally {
      setBusy(false);
    }
  };

  if (enrollment) {
    return (
      <div className="sform">
        <Enroll
          enrollment={enrollment}
          onCode={async (code) => {
            await api.resetAuthenticatorConfirm({ code });
            onDone();
          }}
        />
      </div>
    );
  }

  return (
    <form className="sform" onSubmit={begin}>
      <Field label="Master password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoFocus disabled={busy} />
      <div className="ob-field">
        <span className="ob-field-label">Authenticator code</span>
        <CodeInput value={code} onChange={setCode} disabled={busy} error={!!error} />
      </div>
      <p className={error ? "error-text" : "note"} role={error ? "alert" : undefined}>
        {error ? errorText(error) : "Lost the phone? Lock and use the recovery key."}
      </p>
      <div className="actions">
        <Button type="submit" variant="primary" busy={busy} disabled={!ready}>
          Continue
        </Button>
      </div>
    </form>
  );
}

function NewRecoveryKey({ onDone }: { onDone: () => void }) {
  const toast = useToast();
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [groups, setGroups] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!password || code.length !== 6 || busy) return;
    setBusy(true);
    setError(null);
    try {
      setGroups((await api.newRecoveryKey({ password, code })).groups);
      setPassword("");
      setCode("");
    } catch (err) {
      setError(err);
      setCode("");
    } finally {
      setBusy(false);
    }
  };

  if (groups) {
    const copy = () => api.copyText({ value: groups.join("-") }).then(() => toast.show({ text: "Copied" }), (e) => toast.show({ text: errorText(e), tone: "bad" }));
    const print = () => api.printRecoveryKey({ groups }).catch((e) => toast.show({ text: errorText(e), tone: "bad" }));
    return (
      <div className="sform">
        <p className="note">Your new recovery key. Save it now: it won't be shown again.</p>
        <RecoveryGroups groups={groups} />
        <div className="actions">
          <Button variant="primary" onClick={() => (setGroups(null), onDone())}>
            I saved it
          </Button>
          <Button variant="quiet" icon="copy" onClick={() => void copy()}>
            Copy
          </Button>
          <Button variant="quiet" icon="printer" onClick={() => void print()}>
            Print
          </Button>
        </div>
      </div>
    );
  }

  return (
    <form className="sform" onSubmit={submit}>
      <Field label="Master password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoFocus disabled={busy} />
      <div className="ob-field">
        <span className="ob-field-label">Authenticator code</span>
        <CodeInput value={code} onChange={setCode} disabled={busy} error={!!error} />
      </div>
      {error ? <p className="error-text" role="alert">{errorText(error)}</p> : null}
      <div className="actions">
        <Button type="submit" variant="primary" busy={busy} disabled={!password || code.length !== 6}>
          Make a new key
        </Button>
      </div>
    </form>
  );
}
