import { CodeInput, Icon } from "@obskure/ui";
import { useEffect, useRef, useState } from "react";
import type { Enrollment } from "../lib/api";
import { errorText } from "../lib/errors";
import { useWindowSize } from "../lib/hooks";
import { QrCode } from "./QrCode";
import "./Enroll.css";

interface EnrollProps {
  enrollment: Enrollment;
  /** Resolves when the code is accepted; rejects to show the error. */
  onCode: (code: string) => Promise<void>;
}

/** QR or, for those who cannot scan, the key in its place; six boxes that submit themselves. */
export function Enroll({ enrollment, onCode }: EnrollProps) {
  const [showKey, setShowKey] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const flipped = useRef(false);
  const { height } = useWindowSize();
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  // The toggle is a different button in each view; keep focus on it across the swap.
  useEffect(() => {
    if (flipped.current) toggle.current?.focus();
  }, [showKey]);

  const flip = (next: boolean) => {
    flipped.current = true;
    setShowKey(next);
  };

  const submit = async (value: string) => {
    setBusy(true);
    setError(null);
    try {
      await onCode(value);
    } catch (e) {
      setError(e);
      setCode("");
      setBusy(false);
    }
  };

  return (
    <div className="enroll">
      {showKey ? (
        <div className="enroll-keyview">
          <p className="enroll-key mono" aria-label="Authenticator key">
            {enrollment.secret.split(" ").map((g, i) => (
              <span key={i}>{g}</span>
            ))}
          </p>
          <div className="enroll-side">
            <p className="note">Type it into your authenticator app.</p>
            <button ref={toggle} type="button" className="link" onClick={() => flip(false)}>
              <Icon name="qr" size={16} />
              Show QR code
            </button>
          </div>
        </div>
      ) : (
        <div className="enroll-qr">
          <QrCode matrix={enrollment.qr} module={height < 640 ? 4 : 5} />
          <div className="enroll-side">
            <p className="note">Scan it with your authenticator app.</p>
            <button ref={toggle} type="button" className="link" onClick={() => flip(true)}>
              <Icon name="key" size={16} />
              Show key
            </button>
          </div>
        </div>
      )}
      <div className="enroll-code">
        <span className="ob-field-label" aria-hidden>
          Code from the app
        </span>
        <CodeInput value={code} onChange={(v) => (setCode(v), setError(null))} onComplete={submit} disabled={busy} error={!!error} autoFocus label="Code from the app" />
        <p className="enroll-error" role="alert">
          {error ? errorText(error) : ""}
        </p>
      </div>
    </div>
  );
}
