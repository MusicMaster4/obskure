import { Logo, Moon, ToastProvider } from "@obskure/ui";
import { useState } from "react";
import { useStatus, useTab } from "./hooks";
import { Gate } from "./views/Gate";
import { Generator } from "./views/Generator";
import { Vault } from "./views/Vault";
import type { Worker } from "./worker";

export function App({ worker, start = "vault" }: { worker: Worker; start?: "vault" | "generator" }) {
  return (
    <ToastProvider>
      <Screen worker={worker} start={start} />
    </ToastProvider>
  );
}

function Screen({ worker, start }: { worker: Worker; start: "vault" | "generator" }) {
  const status = useStatus(worker);
  const tab = useTab(worker);
  const [view, setView] = useState(start);

  if (!status || status.state === "idle" || status.state === "connecting") {
    return (
      <div className="pp-gate">
        <header className="pp-top">
          <Logo size={15} phase={0} />
        </header>
        <div className="pp-gate-body">
          <Moon phase={0.04} cells={44} scale={2} shade="var(--chamber)" label="Connecting" />
        </div>
      </div>
    );
  }
  if (status.state !== "ready") return <Gate status={status} worker={worker} />;
  if (view === "generator") return <Generator worker={worker} tab={tab} onBack={() => setView("vault")} />;
  return <Vault worker={worker} tab={tab} onGenerator={() => setView("generator")} />;
}
