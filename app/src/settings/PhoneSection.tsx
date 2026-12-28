import { Button, CodeInput, Field } from "@obskure/ui";
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { api } from "../lib/api";
import { errorText, isCode } from "../lib/errors";
import { useEscape } from "../lib/hooks";
import { QrCode } from "../parts/QrCode";
import { SettingGroup, SettingRow } from "./Row";
import { useSettingError } from "./Settings";

export function PhoneSection({ linked, pending }: { linked: boolean; pending: boolean }) {
  const [open, setOpen] = useState(false);
  const failed = useSettingError();
  const close = useCallback(() => setOpen(false), []);
  useEscape(open, close);
  useEffect(() => { if (linked) close(); }, [linked, close]);

  return (
    <SettingGroup title="Android">
      <SettingRow title={linked ? "Linked phone" : "Link a phone"} hint={linked
        ? "Unlinking stops sync. The phone keeps its last copy."
        : "Keep an offline copy of your passwords. Connect both devices to Tailscale."}
        below={open && !linked ? <LinkForm close={close} /> : undefined}>
        {linked ? (
          <Button size="sm" onClick={() => void api.unlinkPhone().catch(failed)}>Unlink</Button>
        ) : (
          <Button size="sm" onClick={() => setOpen(!open)} aria-expanded={open}>{open ? "Close" : "Link phone"}</Button>
        )}
      </SettingRow>
      {linked && (
        <SettingRow title="Lock both devices" hint={pending ? "Phone lock pending" : "Offline devices lock when they reconnect."}>
          <Button size="sm" onClick={() => void api.lock().catch(failed)}>Lock now</Button>
        </SettingRow>
      )}
    </SettingGroup>
  );
}

function cancelInvite() {
  // Never unlink a phone that finished pairing while the form was closing.
  void api.unlinkPhone({ cancelOnly: true }).catch(() => {});
}

function LinkForm({ close }: { close: () => void }) {
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [link, setLink] = useState<Awaited<ReturnType<typeof api.linkPhone>> | null>(null);

  const plate = useRef<HTMLDivElement>(null);
  const active = useRef(true);
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      cancelInvite();
    };
  }, []);

  useEffect(() => {
    if (!link) return;
    plate.current?.scrollIntoView({ block: "nearest" });
    const timer = window.setTimeout(close, 120_000);
    window.addEventListener("blur", close);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("blur", close);
    };
  }, [link, close]);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (busy || !password || code.length !== 6) return;
    setBusy(true);
    setError("");
    try {
      const invite = await api.linkPhone({ password, code });
      if (!active.current || !document.hasFocus()) {
        cancelInvite();
        close();
        return;
      }
      setLink(invite);
      setPassword("");
    } catch (err) {
      setError(isCode(err, "offline") ? "Connect Tailscale on this PC and try again." : errorText(err));
    } finally {
      setCode("");
      setBusy(false);
    }
  }

  if (link) return (
    <div className="sform phone-qr" ref={plate}>
      <p>Scan with Obskure on Android.</p>
      <QrCode matrix={link.qr} module={6} label="Scan to link Obskure on Android" />
      <p className="note">Private, single use. Expires in 2 minutes.</p>
      <Button size="sm" onClick={close}>Cancel</Button>
    </div>
  );
  return (
    <form className="sform" onSubmit={submit}>
      <Field autoFocus label="Master password" type="password" value={password} onChange={(e) => setPassword(e.target.value)} disabled={busy} />
      <span className="ob-field-label">Authenticator code</span>
      <CodeInput value={code} onChange={setCode} disabled={busy} />
      {error && <p role="alert" className="error-text">{error}</p>}
      <div className="actions">
        <Button type="submit" busy={busy} variant="primary" disabled={!password || code.length !== 6}>Show QR code</Button>
      </div>
    </form>
  );
}
