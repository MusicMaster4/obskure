/** Every state before the vault is usable: not installed, not running, not connected, pairing, locked. */
import { Button, Logo, Moon, Resolve } from "@obskure/ui";
import { useState } from "react";
import type { PopupStatus } from "../../shared/messages";
import { useKeys } from "../hooks";
import type { Worker } from "../worker";

interface Copy {
  title: string;
  text: string;
  phase: number;
  action?: { label: string; t: "retry" | "pair" | "unlock"; primary: boolean };
}

function copyFor(s: PopupStatus): Copy {
  switch (s.state) {
    case "missing":
      return { title: "Not installed", text: "Install the Obskure app on this computer.", phase: 0, action: { label: "Try again", t: "retry", primary: false } };
    case "offline":
      return { title: "Not running", text: "Start Obskure on this computer.", phase: 0, action: { label: "Try again", t: "retry", primary: true } };
    case "unpaired":
      return {
        title: "Not connected",
        text: s.denied ? "Not allowed in Obskure, or the code ran out." : "Link this browser to the Obskure app.",
        phase: 0.12,
        action: { label: s.denied ? "Try again" : "Connect", t: "pair", primary: true },
      };
    case "locked":
      return { title: "Locked", text: "Unlock Obskure to fill logins.", phase: 0, action: { label: "Unlock", t: "unlock", primary: true } };
    default:
      return { title: "obskure", text: "", phase: 0.04 };
  }
}

export function Gate({ status, worker }: { status: PopupStatus; worker: Worker }) {
  if (status.state === "pairing") return <Pairing code={status.code} worker={worker} />;
  return <Waiting status={status} worker={worker} />;
}

function Waiting({ status, worker }: { status: PopupStatus; worker: Worker }) {
  const [busy, setBusy] = useState(false);
  const c = copyFor(status);
  // Enter runs the one action, without a focus ring drawn on it before anyone touched the keyboard.
  useKeys((e) => {
    if (e.key !== "Enter" || !c.action || busy || e.target !== document.body) return false;
    void run(c.action.t);
    return true;
  }, [c.action?.t, busy]);

  const run = async (t: "retry" | "pair" | "unlock") => {
    setBusy(true);
    try {
      await worker.request({ t });
    } catch {
      // The status push says what happened.
    } finally {
      setTimeout(() => setBusy(false), 600);
    }
  };

  return (
    <div className="pp-gate">
      <header className="pp-top">
        <Logo size={15} phase={0} />
      </header>
      <div className="pp-gate-body">
        <Moon phase={c.phase} cells={44} scale={2} shade="var(--chamber)" label={c.title} />
        <Resolve as="h1" text={c.title} className="pp-gate-title" />
        <p className="pp-gate-text" aria-live="polite">
          {c.text}
        </p>
        <div className="pp-gate-actions">
          {c.action && (
            <Button variant={c.action.primary ? "primary" : "secondary"} busy={busy} onClick={() => void run(c.action!.t)}>
              {c.action.label}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}

function Pairing({ code, worker }: { code: string | null; worker: Worker }) {
  const digits = code ? code.split(" ") : null;
  return (
    <div className="pp-gate">
      <header className="pp-top">
        <Logo size={15} phase={0.12} />
      </header>
      <div className="pp-gate-body">
        <Moon phase={code ? 0.5 : 0.2} cells={44} scale={2} shade="var(--chamber)" duration={900} />
        {digits ? (
          <>
            <h1 className="pp-code" aria-label={`Code ${code}`}>
              <span>{digits[0]}</span>
              <span>{digits[1]}</span>
            </h1>
            <p className="pp-gate-text">Same code in Obskure? Click Allow there.</p>
          </>
        ) : (
          <>
            <Resolve as="h1" text="Connecting" className="pp-gate-title" />
            <p className="pp-gate-text">Waiting for Obskure.</p>
          </>
        )}
        <div className="pp-gate-actions">
          <Button variant="quiet" onClick={() => void worker.request({ t: "cancel-pair" }).catch(() => undefined)}>
            Cancel
          </Button>
        </div>
      </div>
    </div>
  );
}
