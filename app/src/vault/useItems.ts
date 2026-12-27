import { useCallback, useEffect, useRef, useState } from "react";
import { api, type ItemSummary } from "../lib/api";
import { useEvent } from "../lib/hooks";

export function useItems() {
  const [items, setItems] = useState<ItemSummary[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const request = useRef(0);

  const reload = useCallback(async () => {
    const id = ++request.current;
    try {
      const next = await api.listItems();
      if (id === request.current) {
        setItems(next);
        setError(null);
      }
    } catch (e) {
      if (id === request.current) setError(e);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);
  useEvent("items", () => void reload());

  return { items, error, reload };
}

const collator = new Intl.Collator("en", { sensitivity: "base", numeric: true });

export const byName = (a: ItemSummary, b: ItemSummary) => collator.compare(a.title, b.title) || collator.compare(a.username, b.username);

/** Favorites first, then by name. */
export function sortItems(items: ItemSummary[]): ItemSummary[] {
  return [...items].sort((a, b) => Number(b.favorite) - Number(a.favorite) || byName(a, b));
}

/** Title matches first, then username and address. */
export function searchItems(items: ItemSummary[], query: string): ItemSummary[] {
  const q = query.trim().toLowerCase();
  if (!q) return sortItems(items);
  const rank = (it: ItemSummary) => {
    const t = it.title.toLowerCase();
    if (t.startsWith(q)) return 0;
    if (t.includes(q)) return 1;
    if (it.host.includes(q) || it.username.toLowerCase().includes(q)) return 2;
    if (it.urls.some((u) => u.toLowerCase().includes(q))) return 3;
    return -1;
  };
  return items
    .map((it) => ({ it, r: rank(it) }))
    .filter((x) => x.r >= 0)
    .sort((a, b) => a.r - b.r || byName(a.it, b.it))
    .map((x) => x.it);
}

export const isWeak = (it: ItemSummary) => it.strength !== null && it.strength < 3;
