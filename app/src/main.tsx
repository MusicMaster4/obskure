import "@obskure/ui/fonts.css";
import "@obskure/ui/tokens.css";
import "@obskure/ui/base.css";
import "@obskure/ui/components.css";
import "./app.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { App } from "./App";
import { api, type AppState } from "./lib/api";
import type { Preview } from "./lib/nav";
import { native } from "./lib/platform";

/** What the lock screen draws with. Text stays invisible until its font is in. */
const FONTS = ['400 14px "Instrument Sans"', '600 14px "Instrument Sans"', '400 14px "Redaction"', '400 14px "Commit Mono"'];
/** Never wait longer than this for the first paint. */
const READY_MS = 400;

/**
 * Every lock rebuilds the window, so the first paint has to be the right screen,
 * complete: the state and the fonts first, then one synchronous render.
 */
async function ready(): Promise<AppState | null> {
  const state = api.getState().catch(() => null);
  const fonts = Promise.all(FONTS.map((f) => document.fonts.load(f))).catch(() => undefined);
  const late = new Promise<null>((r) => window.setTimeout(() => r(null), READY_MS));
  return Promise.race([Promise.all([state, fonts]).then(([s]) => s), late]);
}

async function start() {
  let preview: Preview | undefined;
  // The browser preview. import.meta.env.DEV is false in production builds,
  // so the bundler drops this branch and the mock with it.
  if (import.meta.env.DEV && !native) {
    const { installMock } = await import("./lib/mock");
    preview = installMock(new URLSearchParams(location.search));
  }
  const initial = await ready();
  const root = createRoot(document.getElementById("root")!);
  flushSync(() =>
    root.render(
      <StrictMode>
        <App preview={preview} initial={initial} />
      </StrictMode>,
    ),
  );
}

void start();
