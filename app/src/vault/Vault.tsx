import { useToast } from "@obskure/ui";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, type ItemSummary } from "../lib/api";
import { errorText, isCode, Cancelled } from "../lib/errors";
import { useGuard } from "../lib/guard";
import { EmptyVault } from "./EmptyVault";
import { ItemDetail } from "./ItemDetail";
import { ItemEditor } from "./ItemEditor";
import { ItemList, type ItemListHandle } from "./ItemList";
import { searchItems } from "./useItems";
import "./Vault.css";

interface VaultProps {
  items: ItemSummary[] | null;
  error: unknown;
  reload: () => Promise<void>;
  selected: string | null;
  onSelect: (id: string | null) => void;
  query: string;
  onQuery: (q: string) => void;
  onDeleted: () => void;
  startEditing?: boolean;
  /** Search or a new item, asked for from another screen. */
  request?: { kind: "search" | "create"; n: number } | null;
  onRequestDone?: () => void;
}

type Mode = { kind: "view" } | { kind: "edit"; id: string } | { kind: "new" };

const typing = (el: Element | null) => !!el && (el.matches("input, textarea, select, [contenteditable='true']") || !!el.closest("[role='dialog']"));

export function Vault({ items, error, reload, selected, onSelect, query, onQuery, onDeleted, startEditing, request, onRequestDone }: VaultProps) {
  const toast = useToast();
  const guard = useGuard();
  const list = useRef<ItemListHandle>(null);
  const [mode, setMode] = useState<Mode>(request?.kind === "create" ? { kind: "new" } : startEditing && selected ? { kind: "edit", id: selected } : { kind: "view" });

  useEffect(() => {
    if (!request) return;
    if (request.kind === "create") setMode({ kind: "new" });
    const t = requestAnimationFrame(() => {
      if (request.kind === "search") list.current?.focusSearch();
      onRequestDone?.();
    });
    return () => cancelAnimationFrame(t);
  }, [request, onRequestDone]);

  const live = useMemo(() => (items ?? []).filter((i) => !i.deletedAt), [items]);
  const deletedCount = (items?.length ?? 0) - live.length;
  const visible = useMemo(() => searchItems(live, query), [live, query]);
  const current = visible.find((i) => i.id === selected) ?? null;
  // The list a selection was made against. An id missing from that same list
  // may still be on its way (just saved or restored), so it is not replaced yet.
  const [chosenAgainst, setChosenAgainst] = useState<{ id: string | null; items: ItemSummary[] | null }>({ id: selected, items: null });
  if (chosenAgainst.id !== selected) setChosenAgainst({ id: selected, items });

  useEffect(() => {
    if (!items || mode.kind !== "view" || current) return;
    const known = live.some((i) => i.id === selected);
    const settled = chosenAgainst.items !== items;
    if ((known || settled || !selected) && visible.length) onSelect(visible[0]!.id);
  }, [items, live, current, selected, visible, mode.kind, onSelect, chosenAgainst]);

  const copy = async (item: ItemSummary, field: "username" | "password") => {
    if (field === "username" ? !item.username : !item.hasPassword) return;
    try {
      await guard(() => api.copy({ id: item.id, field }));
      toast.show({ text: field === "password" ? "Password copied" : "Username copied" });
    } catch (e) {
      if (!(e instanceof Cancelled)) toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  const remove = async (item: ItemSummary) => {
    const index = visible.findIndex((i) => i.id === item.id);
    const next = visible[index + 1] ?? visible[index - 1] ?? null;
    try {
      await api.deleteItem({ id: item.id });
      onSelect(next?.id ?? null);
      toast.show({
        text: `Deleted ${item.title}`,
        action: {
          label: "Undo",
          run: () => {
            void api.restoreItem({ id: item.id }).then(
              () => onSelect(item.id),
              (e) => toast.show({ text: errorText(e), tone: "bad" }),
            );
          },
        },
      });
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const ctrl = (e.ctrlKey || e.metaKey) && !e.altKey;
      const key = e.key.toLowerCase();
      if (ctrl && key === "k") {
        e.preventDefault();
        list.current?.focusSearch();
      } else if (key === "/" && !ctrl && !typing(document.activeElement)) {
        e.preventDefault();
        list.current?.focusSearch();
      } else if (ctrl && key === "n" && !e.shiftKey) {
        e.preventDefault();
        setMode({ kind: "new" });
      } else if (ctrl && (key === "c" || key === "b") && mode.kind === "view" && current) {
        if (typing(document.activeElement) || (window.getSelection()?.toString() ?? "") !== "") return;
        e.preventDefault();
        void copy(current, key === "c" ? "password" : "username");
      } else if (ctrl && key === "e" && mode.kind === "view" && current) {
        e.preventDefault();
        setMode({ kind: "edit", id: current.id });
      } else if (e.key === "Delete" && !ctrl && mode.kind === "view" && current && !typing(document.activeElement)) {
        e.preventDefault();
        void remove(current);
      } else if (e.key === "Escape" && mode.kind === "view" && query && !typing(document.activeElement)) {
        e.preventDefault();
        onQuery("");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (items && live.length === 0 && mode.kind !== "new") {
    return (
      <div className="pane">
        <EmptyVault onAdd={() => setMode({ kind: "new" })} deletedCount={deletedCount} onDeleted={onDeleted} />
      </div>
    );
  }

  return (
    <div className="vault">
      <ItemList
        ref={list}
        items={items ? visible : null}
        total={live.length}
        selected={mode.kind === "new" ? null : selected}
        onSelect={(id) => {
          onSelect(id);
          if (mode.kind !== "view") setMode({ kind: "view" });
        }}
        query={query}
        onQuery={onQuery}
        onNew={() => setMode({ kind: "new" })}
        deletedCount={deletedCount}
        onDeleted={onDeleted}
        error={error}
        onRetry={() => void reload()}
      />
      <div className="pane">
        {mode.kind === "new" ? (
          <ItemEditor
            key="new"
            onCancel={() => setMode({ kind: "view" })}
            onSaved={(it) => {
              onQuery("");
              onSelect(it.id);
              setMode({ kind: "view" });
              toast.show({ text: `Saved ${it.title}`, tone: "good" });
            }}
          />
        ) : mode.kind === "edit" && current ? (
          <ItemEditor
            key={`edit-${current.id}`}
            item={current}
            onCancel={() => setMode({ kind: "view" })}
            onSaved={(it) => {
              setMode({ kind: "view" });
              toast.show({ text: `Saved ${it.title}`, tone: "good" });
            }}
          />
        ) : current ? (
          <ItemDetail
            key={current.id}
            item={current}
            onEdit={() => setMode({ kind: "edit", id: current.id })}
            onDelete={() => void remove(current)}
            onFavorite={async () => {
              try {
                await api.saveItem({ item: { id: current.id, kind: current.kind, title: current.title, username: current.username, urls: current.urls, favorite: !current.favorite } });
              } catch (e) {
                if (!isCode(e, "code_required")) toast.show({ text: errorText(e), tone: "bad" });
              }
            }}
          />
        ) : null}
      </div>
    </div>
  );
}
