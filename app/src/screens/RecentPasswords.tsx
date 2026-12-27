import { Button, IconButton, Obscured, useToast } from "@obskure/ui";
import { useCallback, useEffect, useState } from "react";
import { api, type GeneratedEntry } from "../lib/api";
import { Cancelled, errorText } from "../lib/errors";
import { ago } from "../lib/format";
import { useGuard } from "../lib/guard";
import { useEscape, useNow } from "../lib/hooks";

/** Passwords Obskure made lately, so none gets lost. Absent when there are none. */
export function RecentPasswords({ version }: { version: number }) {
  const toast = useToast();
  const [entries, setEntries] = useState<GeneratedEntry[] | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const now = useNow(30_000, !!entries?.length);
  useEscape(confirming, () => setConfirming(false));

  const load = useCallback(() => {
    api.listGenerated().then(setEntries, () => {});
  }, []);

  useEffect(load, [load, version]);
  // The browser may have made one while the app was in the background.
  useEffect(() => {
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [load]);

  const fail = useCallback(
    (e: unknown) => {
      if (!(e instanceof Cancelled)) toast.show({ text: errorText(e), tone: "bad" });
    },
    [toast],
  );

  const clear = async () => {
    setBusy(true);
    try {
      await api.clearGenerated();
      setEntries([]);
      setConfirming(false);
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  if (!entries?.length) return null;

  return (
    <section className="recent" aria-labelledby="recent-title">
      <div className="recent-head">
        <h2 className="recent-title" id="recent-title">
          Recent
        </h2>
        {confirming ? (
          <div className="recent-confirm" role="group" aria-label="Clear recent passwords">
            <span>Clear all {entries.length}? Saved logins stay.</span>
            <Button size="sm" variant="danger" onClick={() => void clear()} busy={busy}>
              Clear
            </Button>
            <Button size="sm" variant="quiet" onClick={() => setConfirming(false)} disabled={busy} autoFocus>
              Cancel
            </Button>
          </div>
        ) : (
          <button type="button" className="link" onClick={() => setConfirming(true)}>
            Clear
          </button>
        )}
      </div>
      <ul className="recent-list">
        {entries.map((entry) => (
          <RecentRow key={entry.id} entry={entry} now={now} onError={fail} />
        ))}
      </ul>
    </section>
  );
}

function RecentRow({ entry, now, onError }: { entry: GeneratedEntry; now: number; onError: (e: unknown) => void }) {
  const guard = useGuard();
  const toast = useToast();
  const site = entry.host || "Made here";
  const reveal = useCallback(() => guard(() => api.revealGenerated({ id: entry.id })), [guard, entry.id]);

  const copy = async () => {
    try {
      await guard(() => api.copyGenerated({ id: entry.id }));
      toast.show({ text: "Password copied" });
    } catch (e) {
      onError(e);
    }
  };

  return (
    <li className="recent-row">
      <span className="recent-text">
        <span className={entry.host ? "recent-site" : "recent-site is-here"} title={entry.host || undefined}>
          {site}
        </span>
        <span className="recent-when">{ago(entry.createdAt, now)}</span>
      </span>
      <Obscured label={entry.host ? `Password for ${entry.host}` : "Password made here"} reveal={reveal} width={132} onError={onError} />
      <IconButton size="sm" icon="copy" label={entry.host ? `Copy password for ${entry.host}` : "Copy password made here"} onClick={() => void copy()} />
    </li>
  );
}
