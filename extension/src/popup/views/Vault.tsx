/** The open vault: logins for the current site, search below, generator and lock at the bottom. */
import { Field, Icon, Logo, Moon, useToast } from "@obskure/ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { SiteReply } from "../../shared/messages";
import { useKeys } from "../hooks";
import { WorkerError, type SearchResult, type Worker } from "../worker";
import { ItemRow, type RowItem } from "./ItemRow";

const ERRORS: Record<string, string> = {
  not_found: "No login form on this page",
  mismatch: "This login is for another site",
  insecure: "Not filled: the page is not secure",
  locked: "Obskure is locked",
  timeout: "Obskure did not answer",
};

const message = (e: unknown) => ERRORS[e instanceof WorkerError ? e.code : ""] ?? "Something went wrong";

export function Vault({ worker, tab, onGenerator }: { worker: Worker; tab: number | null | undefined; onGenerator(): void }) {
  const toast = useToast();
  const [site, setSite] = useState<SiteReply | null>(null);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<SearchResult[] | null>(null);
  const [selected, setSelected] = useState(0);
  const search = useRef<HTMLInputElement>(null);

  const loadSite = useCallback(() => {
    if (tab === undefined) return;
    if (tab === null) {
      setSite({ host: "", fields: false, items: [] });
      return;
    }
    worker
      .request({ t: "site", tabId: tab })
      .then(setSite)
      .catch(() => setSite({ host: "", fields: false, items: [] }));
  }, [worker, tab]);

  useEffect(loadSite, [loadSite]);
  useEffect(() => worker.onItems(loadSite), [worker, loadSite]);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setResults(null);
      return;
    }
    let live = true;
    const timer = setTimeout(() => {
      worker
        .request({ t: "search", q })
        .then((r) => live && setResults(r.items))
        .catch(() => live && setResults([]));
    }, 90);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [worker, query]);

  const searching = query.trim() !== "";
  const host = site?.host ?? "";
  const list: RowItem[] = useMemo(() => {
    if (searching) return results ?? [];
    return (site?.items ?? []).map((x) => ({ ...x, host }));
  }, [searching, results, site, host]);

  useEffect(() => setSelected(0), [searching, list.length]);

  const copy = async (item: RowItem, field: "username" | "password" | "otp") => {
    try {
      const r = await worker.request({ t: "copy", id: item.id, field });
      const what = field === "otp" ? "Code" : field === "username" ? "Username" : "Password";
      toast.show({ text: r.seconds ? `${what} copied. Clears in ${r.seconds} s` : `${what} copied`, tone: "good" });
    } catch (e) {
      toast.show({ text: message(e), tone: "bad" });
    }
  };

  const fill = async (item: RowItem) => {
    if (tab == null) return;
    try {
      await worker.request({ t: "fill", tabId: tab, id: item.id });
      window.close();
    } catch (e) {
      toast.show({ text: message(e), tone: "bad" });
    }
  };

  const run = (item: RowItem) => (searching ? void copy(item, "password") : void fill(item));

  const lock = () => {
    worker.request({ t: "lock" }).catch(() => undefined);
  };

  useKeys(
    (e) => {
      const item = list[selected];
      const typing = document.activeElement === search.current;
      if ((e.key === "/" && !typing) || (e.key.toLowerCase() === "k" && e.ctrlKey)) {
        search.current?.focus();
        return true;
      }
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        if (!list.length) return false;
        const d = e.key === "ArrowDown" ? 1 : -1;
        setSelected((s) => (s + d + list.length) % list.length);
        return true;
      }
      if (e.key === "Enter" && item) {
        run(item);
        return true;
      }
      if (e.key === "Escape") {
        if (query) {
          setQuery("");
          return true;
        }
        return false;
      }
      if (e.ctrlKey && e.key.toLowerCase() === "l") {
        lock();
        return true;
      }
      const selection = window.getSelection()?.toString() ?? "";
      const inputSelection = typing && search.current && search.current.selectionStart !== search.current.selectionEnd;
      if (e.ctrlKey && e.key.toLowerCase() === "c" && item && !selection && !inputSelection) {
        void copy(item, "password");
        return true;
      }
      if (e.ctrlKey && e.key.toLowerCase() === "b" && item) {
        void copy(item, "username");
        return true;
      }
      return false;
    },
    [list, selected, query, searching],
  );

  const rowId = (i: number) => `pp-item-${i}`;

  return (
    <div className="pp-vault">
      <header className="pp-top">
        <Logo size={15} phase={1} />
        {host && (
          <span className="pp-site" title={host}>
            <Icon name="globe" size={14} />
            {host}
          </span>
        )}
      </header>

      <section className="pp-list-wrap" aria-label={searching ? "Search results" : host ? `Logins for ${host}` : "Logins"}>
        {!searching && <h2 className="pp-label">{host ? "This site" : "No site"}</h2>}
        {searching && <h2 className="pp-label">Results</h2>}
        {site === null && !searching ? (
          <ul className="pp-list" aria-hidden>
            {[0, 1].map((i) => (
              <li key={i} className="pp-skeleton">
                <i className="pp-sk-glyph" />
                <span>
                  <i style={{ width: 110 - i * 30 }} />
                  <i style={{ width: 70 }} />
                </span>
              </li>
            ))}
          </ul>
        ) : list.length > 0 ? (
          <ul className="pp-list" role="listbox" id="pp-list" aria-label="Logins">
            {list.map((item, i) => (
              <ItemRow
                key={item.id}
                id={rowId(i)}
                item={item}
                verb={searching ? "Copy password for" : "Fill"}
                detail={searching ? [item.username, item.host].filter(Boolean).join(" \u00b7 ") : item.username || "No username"}
                selected={i === selected}
                onSelect={() => setSelected(i)}
                onRun={() => run(item)}
                onCopy={(f) => void copy(item, f)}
              />
            ))}
          </ul>
        ) : (
          <p className="pp-empty">
            <strong>{searching ? "Nothing found" : host ? "No logins here" : "No site open"}</strong>
            <span>{searching ? "Try a site, a name or a username." : host ? `Sign in on ${host} and Obskure offers to save it.` : "Open a site to see its logins."}</span>
          </p>
        )}
      </section>

      <div className="pp-search">
        <Field
          ref={search}
          placeholder="Search"
          aria-label="Search"
          value={query}
          onChange={(e) => setQuery(e.currentTarget.value)}
          role="combobox"
          aria-expanded={list.length > 0}
          aria-controls="pp-list"
          aria-activedescendant={list.length ? rowId(selected) : undefined}
          end={<kbd className="pp-kbd">/</kbd>}
        />
      </div>

      <footer className="pp-bottom">
        <button type="button" className="pp-tool" onClick={onGenerator}>
          <Icon name="generator" size={18} />
          Generator
        </button>
        <button type="button" className="pp-lock" onClick={lock} aria-label="Lock" title="Lock (Ctrl L)">
          <Moon phase={1} cells={16} scale={2} shade="var(--shelf)" />
        </button>
      </footer>
    </div>
  );
}
