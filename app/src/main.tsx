import "@obskure/ui/fonts.css";
import "@obskure/ui/tokens.css";
import "@obskure/ui/base.css";
import "@obskure/ui/components.css";
import "./app.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import type { Preview } from "./lib/nav";
import { native } from "./lib/platform";

async function start() {
  let preview: Preview | undefined;
  // The browser preview. import.meta.env.DEV is false in production builds,
  // so the bundler drops this branch and the mock with it.
  if (import.meta.env.DEV && !native) {
    const { installMock } = await import("./lib/mock");
    preview = installMock(new URLSearchParams(location.search));
  }
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App preview={preview} />
    </StrictMode>,
  );
}

void start();
