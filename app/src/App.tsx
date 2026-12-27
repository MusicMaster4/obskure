import { ToastProvider, useReducedMotion } from "@obskure/ui";
import { useEffect, useState } from "react";
import type { AppState, Phase } from "./lib/api";
import { GuardProvider } from "./lib/guard";
import { useAppState } from "./lib/hooks";
import type { Preview, Screen, Section, Step } from "./lib/nav";
import { Onboarding } from "./onboarding/Onboarding";
import { SaveNotice } from "./parts/SaveNotice";
import { TitleBar } from "./parts/TitleBar";
import { UpdateBadge } from "./parts/UpdateBadge";
import { Gate } from "./screens/Gate";
import { Shell } from "./screens/Shell";

export interface Nav {
  screen: Screen;
  section: Section;
}

const OPENING_MS = 760;

interface AppProps {
  preview?: Preview;
  /** Read before the first render, so it already shows the right screen. */
  initial?: AppState | null;
}

export function App({ preview, initial = null }: AppProps) {
  const state = useAppState(initial);
  const reduced = useReducedMotion();
  const phase = state?.phase ?? null;
  const [lastPhase, setLastPhase] = useState<Phase | null>(phase);
  const [locks, setLocks] = useState(0);
  const [finishing, setFinishing] = useState<Step | null>(preview?.step === "browser" || preview?.step === "import" ? preview.step : null);
  const [opening, setOpening] = useState(false);
  const [nav, setNav] = useState<Nav>({ screen: preview?.screen ?? "vault", section: preview?.section ?? "security" });

  // Decided during render, so the shell never flashes before the gate has finished opening.
  if (phase !== lastPhase) {
    setLastPhase(phase);
    if (lastPhase === "code" && phase === "unlocked" && !reduced) setOpening(true);
    if (lastPhase === "unlocked" && phase !== "unlocked") setLocks((n) => n + 1);
    if (lastPhase === "onboarding" && phase === "unlocked") setFinishing("browser");
    if (phase !== "unlocked") setFinishing((f) => (phase === "onboarding" ? f : null));
  }

  useEffect(() => {
    if (!opening) return;
    const t = window.setTimeout(() => setOpening(false), OPENING_MS);
    return () => window.clearTimeout(t);
  }, [opening]);

  let content = null;
  if (!state) content = null;
  else if (state.phase === "onboarding" || (state.phase === "unlocked" && finishing)) {
    content = <Onboarding initial={preview} finishing={finishing} onFinished={() => setFinishing(null)} />;
  } else if (state.phase === "unlocked" && !opening) {
    content = (
      <GuardProvider>
        <Shell state={state} nav={nav} setNav={setNav} preview={preview} />
      </GuardProvider>
    );
  } else {
    content = <Gate state={state} opening={opening} />;
  }

  const shellVisible = state?.phase === "unlocked" && !opening && !finishing;
  return (
    // A new provider on every lock: no toast (an Undo, an item title) outlives the open vault.
    <ToastProvider key={locks}>
      <div className="app">
        <TitleBar>
          {shellVisible && state.saveFailed && <SaveNotice />}
          {shellVisible && <UpdateBadge onOpen={() => setNav({ screen: "settings", section: "updates" })} />}
        </TitleBar>
        <main className="stage">{content}</main>
      </div>
    </ToastProvider>
  );
}
