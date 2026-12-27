import { Button } from "@obskure/ui";
import { useState } from "react";
import { api, type BrowserStatus } from "../lib/api";
import { countdown } from "../lib/format";
import { useNow } from "../lib/hooks";
import { Dialog } from "./Dialog";

type Pending = NonNullable<BrowserStatus["pending"]>;

export const groupCode = (code: string) => `${code.slice(0, 3)} ${code.slice(3)}`;

/** The code both sides show, with Allow and Deny. */
export function PairingCode({ pending, onError }: { pending: Pending; onError?: (e: unknown) => void }) {
  const [busy, setBusy] = useState<"allow" | "deny" | null>(null);
  const now = useNow(1000);

  const answer = async (allow: boolean) => {
    setBusy(allow ? "allow" : "deny");
    try {
      await api.answerPairing({ allow });
    } catch (e) {
      onError?.(e);
      setBusy(null);
    }
  };

  return (
    <div className="pairing">
      <p className="pairing-ask">Allow {pending.browser} if it shows the same code.</p>
      <p className="pairing-code mono" aria-label={`Code ${pending.code.split("").join(" ")}`}>
        {groupCode(pending.code)}
      </p>
      <div className="pairing-actions">
        <Button variant="primary" size="sm" busy={busy === "allow"} disabled={!!busy} onClick={() => void answer(true)}>
          Allow
        </Button>
        <Button variant="quiet" size="sm" busy={busy === "deny"} disabled={!!busy} onClick={() => void answer(false)}>
          Deny
        </Button>
        <span className="pairing-time tabular">{countdown(pending.expiresAt - now)}</span>
      </div>
    </div>
  );
}

/** Shown over the vault when an extension asks to connect. */
export function PairingDialog({ pending }: { pending: Pending }) {
  const deny = () => void api.answerPairing({ allow: false }).catch(() => {});
  return (
    <Dialog title={`Connect ${pending.browser}?`} onClose={deny} initialFocus="card">
      <PairingCode pending={pending} />
    </Dialog>
  );
}
