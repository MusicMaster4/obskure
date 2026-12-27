import { Resolve } from "@obskure/ui";
import { useState } from "react";
import { api, type Enrollment, type RecoveryKey } from "../lib/api";
import type { Preview, Step } from "../lib/nav";
import { BrowserSetup } from "../parts/BrowserSetup";
import { Enroll } from "../parts/Enroll";
import { ImportFlow } from "../parts/ImportFlow";
import { Split } from "../parts/Split";
import { Recovery } from "../screens/Recovery";
import { MasterPassword } from "./MasterPassword";
import { RecoveryKeyStep } from "./RecoveryKeyStep";
import { Welcome } from "./Welcome";
import "./Onboarding.css";

const ORDER: Step[] = ["welcome", "password", "authenticator", "recovery", "browser", "import"];
const PHASES = [0.09, 0.2, 0.37, 0.55, 0.74, 0.9];

interface OnboardingProps {
  initial?: Preview;
  /** Set by the app once the vault exists, for the optional last steps. */
  finishing: Step | null;
  onFinished: () => void;
}

export function Onboarding({ initial, finishing, onFinished }: OnboardingProps) {
  const [step, setStep] = useState<Step>(initial?.step ?? "welcome");
  const [mode, setMode] = useState<"create" | "recover">("create");
  const [enrollment, setEnrollment] = useState<Enrollment | null>(initial?.enrollment ?? null);
  const [recovery, setRecovery] = useState<RecoveryKey | null>(initial?.recovery ?? null);
  const [imported, setImported] = useState(false);

  // The vault exists now: forget the setup secrets and move on to the optional steps.
  if (finishing && step !== "browser" && step !== "import") {
    setStep("browser");
    setEnrollment(null);
    setRecovery(null);
  }

  if (mode === "recover" && !finishing) return <Recovery source="file" onBack={() => setMode("create")} />;

  const index = ORDER.indexOf(step);
  const afterBrowser = () => (mode === "recover" ? onFinished() : setStep("import"));

  return (
    <Split phase={PHASES[index] ?? 0} stepKey={step}>
      {step !== "welcome" && mode === "create" && <Steps index={index} />}
      {step === "welcome" && (
        <Welcome
          onCreate={() => setStep("password")}
          onRecover={() => setMode("recover")}
        />
      )}
      {step === "password" && (
        <MasterPassword
          onBack={() => setStep("welcome")}
          onDone={(e) => {
            setEnrollment(e);
            setStep("authenticator");
          }}
        />
      )}
      {step === "authenticator" && enrollment && (
        <>
          <Resolve as="h1" className="title" text="Authenticator" />
          <p className="lede step-lede">Asked after the master password, every time the vault opens.</p>
          <Enroll
            enrollment={enrollment}
            onCode={async (code) => {
              const key = await api.setupConfirm({ code });
              setEnrollment(null);
              setRecovery(key);
              setStep("recovery");
            }}
          />
          <div className="actions">
            <button
              type="button"
              className="link"
              onClick={() => {
                void api.setupCancel();
                setEnrollment(null);
                setStep("password");
              }}
            >
              Start over
            </button>
          </div>
        </>
      )}
      {step === "recovery" && recovery && <RecoveryKeyStep recovery={recovery} />}
      {step === "browser" && (
        <>
          <Resolve as="h1" className="title" text="Browser" />
          <p className="lede step-lede">Fill logins in Chrome. You can do this later in Settings.</p>
          <BrowserSetup onConnected={() => undefined} />
          <div className="actions">
            <button type="button" className="link" onClick={afterBrowser}>
              {mode === "recover" ? "Open the vault" : "Next"}
              <span aria-hidden>→</span>
            </button>
          </div>
        </>
      )}
      {step === "import" && (
        <>
          <Resolve as="h1" className="title" text="Import" />
          <p className="lede step-lede">Bring logins from a browser or another password manager as a CSV file.</p>
          <ImportFlow onAdded={() => setImported(true)} onDone={onFinished} doneLabel="Open the vault" />
          {!imported && (
            <div className="actions">
              <button type="button" className="link" onClick={onFinished}>
                Skip
              </button>
            </div>
          )}
        </>
      )}
    </Split>
  );
}

function Steps({ index }: { index: number }) {
  return (
    <div className="steps" role="img" aria-label={`Step ${index} of ${ORDER.length - 1}`}>
      {ORDER.slice(1).map((s, i) => (
        <span key={s} className={i + 1 < index ? "step-done" : i + 1 === index ? "step-now" : undefined} />
      ))}
    </div>
  );
}
