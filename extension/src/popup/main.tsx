import "@obskure/ui/fonts.css";
import "@obskure/ui/tokens.css";
import "@obskure/ui/base.css";
import "@obskure/ui/components.css";
import "./popup.css";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { connectWorker } from "./worker";

createRoot(document.getElementById("root")!).render(<App worker={connectWorker()} />);
