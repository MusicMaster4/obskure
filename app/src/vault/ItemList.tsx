import { Glyph, Icon, IconButton, Tooltip } from "@obskure/ui";
import { useEffect, useImperativeHandle, useRef, type KeyboardEvent, type Ref } from "react";
import type { ItemSummary } from "../lib/api";
import { errorText } from "../lib/errors";
import { isWeak } from "./useItems";

export interface ItemListHandle {
  focusSearch: () => void;
}

interface ItemListProps {
  items: ItemSummary[] | null;
  total: number;
  selected: string | null;
  onSelect: (id: string) => void;
  query: string;
  onQuery: (q: string) => void;
  onNew: () => void;
  deletedCount: number;
  onDeleted: () => void;
  error: unknown;
  onRetry: () => void;
  ref?: Ref<ItemListHandle>;
}

export function ItemList({ items, total, selected, onSelect, query, onQuery, onNew, deletedCount, onDeleted, error, onRetry, ref }: ItemListProps) {
  const search = useRef<HTMLInputElement>(null);
  const listEl = useRef<HTMLUListElement>(null);

  useImperativeHandle(ref, () => ({
    focusSearch: () => {
      search.current?.focus();
      search.current?.select();
    },
  }));

  // Keep the selected row in view when it changes from the keyboard or elsewhere.
  useEffect(() => {
    const row = listEl.current?.querySelector<HTMLElement>(`[data-id="${CSS.escape(selected ?? "")}"]`);
    row?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const move = (delta: number) => {
    if (!items?.length) return;
    const i = items.findIndex((it) => it.id === selected);
    const next = items[Math.min(items.length - 1, Math.max(0, i < 0 ? 0 : i + delta))];
    if (next) onSelect(next.id);
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      move(e.key === "ArrowDown" ? 1 : -1);
      if (e.currentTarget === listEl.current) focusSelected();
    } else if (e.key === "Home" || e.key === "End") {
      if (e.currentTarget !== listEl.current || !items?.length) return;
      e.preventDefault();
      onSelect((e.key === "Home" ? items[0] : items[items.length - 1])!.id);
      focusSelected();
    } else if (e.key === "Enter" && e.currentTarget === search.current) {
      e.preventDefault();
      if (selected) focusSelected();
    } else if (e.key === "Escape" && e.currentTarget === search.current && query) {
      e.preventDefault();
      e.stopPropagation();
      onQuery("");
    }
  };

  const focusSelected = () =>
    requestAnimationFrame(() => listEl.current?.querySelector<HTMLElement>("[aria-selected='true']")?.focus());

  const favorites = !query ? (items ?? []).filter((i) => i.favorite) : [];
  const rest = !query ? (items ?? []).filter((i) => !i.favorite) : (items ?? []);

  const row = (it: ItemSummary) => {
    const isSelected = it.id === selected;
    const weak = isWeak(it);
    return (
      <li
        key={it.id}
        role="option"
        aria-selected={isSelected}
        data-id={it.id}
        tabIndex={isSelected ? 0 : -1}
        className={isSelected ? "row is-selected" : "row"}
        onClick={() => onSelect(it.id)}
        onKeyDown={(e) => e.key === "Enter" && document.querySelector<HTMLElement>(".detail [data-first]")?.focus()}
      >
        <Glyph host={it.host} title={it.title} size={34} />
        <span className="row-text">
          <span className="row-title">{it.title}</span>
          <span className="row-sub">{it.kind === "note" ? "Note" : it.username || it.host || " "}</span>
        </span>
        {(weak || it.reused) && (
          <Tooltip label={weak && it.reused ? "Weak and reused" : weak ? "Weak password" : "Reused password"} side="left">
            <span className="row-marks" role="img" aria-label={weak && it.reused ? "Weak and reused password" : weak ? "Weak password" : "Reused password"}>
              {weak && <span className="row-mark is-weak" />}
              {it.reused && <span className="row-mark" />}
            </span>
          </Tooltip>
        )}
      </li>
    );
  };

  return (
    <aside className="list">
      <div className="list-head">
        <label className="search">
          <Icon name="search" size={17} />
          <input
            ref={search}
            type="search"
            placeholder="Search"
            aria-label="Search"
            value={query}
            onChange={(e) => onQuery(e.target.value)}
            onKeyDown={onKeyDown}
            spellCheck={false}
            autoComplete="off"
          />
          {query ? (
            <button type="button" className="search-clear" aria-label="Clear search" onClick={() => (onQuery(""), search.current?.focus())}>
              <Icon name="close" size={14} />
            </button>
          ) : (
            <kbd className="search-keys" aria-hidden>
              Ctrl K
            </kbd>
          )}
        </label>
        <IconButton icon="plus" label="New item" keys="Ctrl N" onClick={onNew} side="bottom" />
      </div>
      <div className="list-body">
        {error && !items ? (
          <div className="list-msg">
            <p>{errorText(error)}</p>
            <button type="button" className="link" onClick={onRetry}>
              Try again
            </button>
          </div>
        ) : !items ? (
          <ul className="rows" aria-hidden>
            {Array.from({ length: 7 }, (_, i) => (
              <li key={i} className="row row-skeleton">
                <span className="sk sk-glyph" />
                <span className="row-text">
                  <span className="sk sk-line" style={{ width: `${46 + ((i * 17) % 30)}%` }} />
                  <span className="sk sk-line sk-sub" style={{ width: `${34 + ((i * 23) % 26)}%` }} />
                </span>
              </li>
            ))}
          </ul>
        ) : items.length === 0 ? (
          <div className="list-msg">
            <p>Nothing matches “{query}”.</p>
          </div>
        ) : (
          <ul ref={listEl} className="rows" role="listbox" aria-label={query ? `${items.length} matches` : `${total} items`} onKeyDown={onKeyDown}>
            {favorites.length > 0 && (
              <li className="rows-label" role="presentation">
                Favorites
              </li>
            )}
            {favorites.map(row)}
            {favorites.length > 0 && rest.length > 0 && (
              <li className="rows-label" role="presentation">
                All
              </li>
            )}
            {rest.map(row)}
          </ul>
        )}
      </div>
      {deletedCount > 0 && (
        <button type="button" className="list-foot" onClick={onDeleted}>
          <Icon name="trash" size={16} />
          Deleted
          <span className="list-foot-count">{deletedCount}</span>
        </button>
      )}
    </aside>
  );
}
