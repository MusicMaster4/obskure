import { useCallback, useEffect, useState } from "react";
import type { Nav } from "../App";
import { api, type AppState, type BrowserStatus } from "../lib/api";
import { useEvent } from "../lib/hooks";
import type { Preview, Screen } from "../lib/nav";
import { PairingDialog } from "../parts/Pairing";
import { Settings } from "../settings/Settings";
import { Vault } from "../vault/Vault";
import { useItems } from "../vault/useItems";
import { Deleted } from "./Deleted";
import { Generator, type GeneratorState } from "./Generator";
import { HealthScreen } from "./Health";
import { Rail } from "./Rail";
import "./Shell.css";

interface ShellProps {
  state: AppState;
  nav: Nav;
  setNav: (nav: Nav) => void;
  preview?: Preview;
}

export function Shell({ state, nav, setNav, preview }: ShellProps) {
  const { items, error, reload } = useItems();
  const [selected, setSelected] = useState<string | null>(preview?.item ?? null);
  const [query, setQuery] = useState(preview?.query ?? "");
  const [generator, setGenerator] = useState<GeneratorState | null>(null);
  const [pending, setPending] = useState<BrowserStatus["pending"]>(null);
  const [request, setRequest] = useState<{ kind: "search" | "create"; n: number } | null>(preview?.create ? { kind: "create", n: 1 } : null);

  useEvent("browser", (s) => setPending(s.pending));
  useEffect(() => {
    void api.browserStatus().then((s) => setPending(s.pending), () => {});
  }, []);

  const go = (screen: Screen) => setNav({ ...nav, screen });
  const clearRequest = useCallback(() => setRequest(null), []);
  const lock = () => void api.lock();

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const ctrl = (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;
      const key = e.key.toLowerCase();
      if (ctrl && key === "l") {
        e.preventDefault();
        lock();
        return;
      }
      if (nav.screen === "vault" || e.defaultPrevented || document.querySelector("[role='dialog']")) return;
      const typing = !!document.activeElement?.matches("input, textarea, select");
      if (ctrl && (key === "k" || key === "n")) {
        e.preventDefault();
        setRequest((r) => ({ kind: key === "k" ? "search" : "create", n: (r?.n ?? 0) + 1 }));
        setNav({ ...nav, screen: "vault" });
      } else if (key === "/" && !typing) {
        e.preventDefault();
        setRequest((r) => ({ kind: "search", n: (r?.n ?? 0) + 1 }));
        setNav({ ...nav, screen: "vault" });
      } else if (e.key === "Escape" && !typing) {
        e.preventDefault();
        setNav({ ...nav, screen: "vault" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [nav, setNav]);

  const openItem = (id: string) => {
    setSelected(id);
    setQuery("");
    setNav({ ...nav, screen: "vault" });
  };

  let main;
  switch (nav.screen) {
    case "generator":
      main = <Generator state={generator} onState={setGenerator} />;
      break;
    case "health":
      main = <HealthScreen items={items} onOpen={openItem} />;
      break;
    case "settings":
      main = <Settings state={state} section={nav.section} onSection={(section) => setNav({ ...nav, section })} onDeleted={() => go("deleted")} />;
      break;
    case "deleted":
      main = <Deleted items={items} onBack={() => go("vault")} />;
      break;
    default:
      main = (
        <Vault
          items={items}
          error={error}
          reload={reload}
          selected={selected}
          onSelect={setSelected}
          query={query}
          onQuery={setQuery}
          onDeleted={() => go("deleted")}
          startEditing={preview?.edit}
          request={request}
          onRequestDone={clearRequest}
        />
      );
  }

  return (
    <div className="shell">
      <Rail screen={nav.screen} onScreen={go} lockAt={state.lockAt} lockSeconds={state.lockSeconds} onLock={lock} />
      <div className="shell-main" key={nav.screen === "deleted" ? "vault-deleted" : nav.screen}>
        {main}
      </div>
      {pending && <PairingDialog pending={pending} />}
    </div>
  );
}
