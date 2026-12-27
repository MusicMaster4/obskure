// The popup on a fake worker, for screenshots: preview.html?state=locked, ?state=site&q=git, ?view=generator.
import "@obskure/ui/fonts.css";
import "@obskure/ui/tokens.css";
import "@obskure/ui/base.css";
import "@obskure/ui/components.css";
import "./popup.css";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { fakeWorker, scenario } from "./fake";

const params = new URLSearchParams(location.search);
const worker = fakeWorker(scenario(params.get("state") ?? "site"));
const view = params.get("view") === "generator" ? "generator" : "vault";

createRoot(document.getElementById("root")!).render(<App worker={worker} start={view} />);

const q = params.get("q");
if (q) {
  // Type into search the way a person would, once the vault view is up.
  const timer = setInterval(() => {
    const input = document.querySelector<HTMLInputElement>('input[aria-label="Search"]');
    if (!input) return;
    clearInterval(timer);
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(input, q);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }, 30);
}
