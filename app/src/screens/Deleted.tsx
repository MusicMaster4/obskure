import { Button, Glyph, IconButton, useToast } from "@obskure/ui";
import { useMemo, useState } from "react";
import { api, type ItemSummary } from "../lib/api";
import { errorText } from "../lib/errors";
import { ago, daysLeft } from "../lib/format";
import { Dialog } from "../parts/Dialog";
import "./Deleted.css";

interface DeletedProps {
  items: ItemSummary[] | null;
  onBack: () => void;
}

export function Deleted({ items, onBack }: DeletedProps) {
  const toast = useToast();
  const [purging, setPurging] = useState<ItemSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const deleted = useMemo(() => (items ?? []).filter((i) => i.deletedAt).sort((a, b) => b.deletedAt! - a.deletedAt!), [items]);

  const restore = async (it: ItemSummary) => {
    try {
      await api.restoreItem({ id: it.id });
      toast.show({ text: `Restored ${it.title}`, tone: "good" });
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  const purge = async () => {
    if (!purging) return;
    setBusy(true);
    try {
      await api.purgeItem({ id: purging.id });
      setPurging(null);
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="pane">
      <div className="pane-scroll">
        <div className="page">
          <header className="page-head">
            <IconButton icon="arrow-left" label="Back to vault" onClick={onBack} />
            <div>
              <h1 className="page-title">Deleted</h1>
              <p className="note">Removed for good after 30 days.</p>
            </div>
          </header>
          {items && deleted.length === 0 ? (
            <p className="page-empty">Nothing deleted.</p>
          ) : (
            <ul className="deleted">
              {deleted.map((it) => (
                <li key={it.id} className="deleted-row">
                  <Glyph host={it.host} title={it.title} size={34} />
                  <span className="row-text">
                    <span className="row-title">{it.title}</span>
                    <span className="row-sub">{it.username || it.host || (it.kind === "note" ? "Note" : "")}</span>
                  </span>
                  <span className="deleted-when">
                    {ago(it.deletedAt!)}
                    <span>{daysLeft(it.deletedAt!)} days left</span>
                  </span>
                  <Button size="sm" icon="restore" onClick={() => void restore(it)}>
                    Restore
                  </Button>
                  <IconButton size="sm" icon="trash" tone="bad" label={`Delete ${it.title} now`} onClick={() => setPurging(it)} />
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
      {purging && (
        <Dialog title={`Delete ${purging.title} for good?`} onClose={() => setPurging(null)}>
          <p className="dialog-text">It can't be restored after this. Older backups still hold it.</p>
          <div className="dialog-actions">
            <Button variant="quiet" onClick={() => setPurging(null)} disabled={busy}>
              Cancel
            </Button>
            <Button variant="danger" onClick={() => void purge()} busy={busy}>
              Delete
            </Button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
