import { Button, CodeInput } from "@obskure/ui";
import { useState } from "react";
import { api } from "../lib/api";
import { errorText, isCode } from "../lib/errors";
import { Dialog } from "./Dialog";

interface CodePromptProps {
  onDone: () => void;
  onCancel: () => void;
}

export function CodePrompt({ onDone, onCancel }: CodePromptProps) {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const submit = async (value: string) => {
    setBusy(true);
    setError(null);
    try {
      await api.confirmCode({ code: value });
      onDone();
    } catch (e) {
      setBusy(false);
      setCode("");
      if (isCode(e, "locked", "expired")) onCancel();
      else setError(e);
    }
  };

  return (
    <Dialog title="Authenticator code" onClose={onCancel}>
      <p className="dialog-text">Needed again for this secret.</p>
      <CodeInput value={code} onChange={(v) => (setCode(v), setError(null))} onComplete={submit} disabled={busy} error={!!error} autoFocus />
      <p className="dialog-error" role="alert">
        {error ? errorText(error) : ""}
      </p>
      <div className="dialog-actions">
        <Button variant="quiet" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </Dialog>
  );
}
