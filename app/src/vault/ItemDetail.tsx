import { Glyph, Icon, IconButton, Obscured, OtpCode, PasswordText, Resolve, useToast, type ObscuredHandle } from "@obskure/ui";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { api, type CopyField, type Events, type HistoryEntry, type ItemSummary, type Otp } from "../lib/api";
import { Cancelled, errorText, isCode } from "../lib/errors";
import { ago, date } from "../lib/format";
import { useGuard } from "../lib/guard";
import { useEvent } from "../lib/hooks";
import { isWeak } from "./useItems";

interface ItemDetailProps {
  item: ItemSummary;
  onEdit: () => void;
  onDelete: () => void;
  onFavorite: () => void;
}

const SECRET_WIDTH = 168;
const HIDE_AFTER = 30_000;

export function ItemDetail({ item, onEdit, onDelete, onFavorite }: ItemDetailProps) {
  const guard = useGuard();
  const toast = useToast();
  const [copied, setCopied] = useState<CopyField | null>(null);
  const [clip, setClip] = useState<Events["clipboard"]>(null);
  const [shown, setShown] = useState<{ password: boolean; notes: boolean }>({ password: false, notes: false });
  const password = useRef<ObscuredHandle>(null);
  const notes = useRef<ObscuredHandle>(null);

  useEvent("clipboard", (c) => {
    setClip(c);
    if (!c) setCopied(null);
  });

  // Without a clipboard event the label still goes back after a moment.
  useEffect(() => {
    if (!copied || clip) return;
    const t = window.setTimeout(() => setCopied(null), 1600);
    return () => window.clearTimeout(t);
  }, [copied, clip]);

  const fail = useCallback(
    (e: unknown) => {
      if (!(e instanceof Cancelled)) toast.show({ text: errorText(e), tone: "bad" });
    },
    [toast],
  );

  const copy = async (field: CopyField) => {
    try {
      await guard(() => api.copy({ id: item.id, field }));
      setCopied(field);
    } catch (e) {
      fail(e);
    }
  };

  const revealPassword = useCallback(() => guard(() => api.reveal({ id: item.id, field: "password" })), [guard, item.id]);
  const revealNotes = useCallback(() => guard(() => api.reveal({ id: item.id, field: "notes" })), [guard, item.id]);
  const onPasswordShown = useCallback((v: boolean) => setShown((s) => ({ ...s, password: v })), []);
  const onNotesShown = useCallback((v: boolean) => setShown((s) => ({ ...s, notes: v })), []);

  const drain = (field: CopyField) => (copied === field && clip ? clip : null);
  const primaryUrl = item.urls[0];

  return (
    <div className="detail pane-scroll">
      <div className="detail-inner">
        <header className="detail-head">
          <Glyph host={item.host} title={item.title} size={52} />
          <div className="detail-titles">
            <Resolve as="h1" className="detail-title" text={item.title} />
            {item.host ? (
              <button type="button" className="detail-host" onClick={() => void api.openSite({ id: item.id }).catch(fail)}>
                {item.host}
                <Icon name="external" size={13} />
              </button>
            ) : (
              <span className="detail-kind">{item.kind === "note" ? "Note" : "Login"}</span>
            )}
          </div>
          <div className="detail-actions">
            <IconButton icon={item.favorite ? "star-filled" : "star"} label={item.favorite ? "Remove from favorites" : "Add to favorites"} active={item.favorite} onClick={onFavorite} />
            <IconButton icon="edit" label="Edit" keys="Ctrl E" onClick={onEdit} />
            <IconButton icon="trash" label="Delete" keys="Del" tone="bad" onClick={onDelete} />
          </div>
        </header>

        <div className="drows">
          {item.username && (
            <Row label="Username" copied={copied === "username"} drain={drain("username")} actions={<CopyButton label="Copy username" keys="Ctrl B" onClick={() => void copy("username")} />}>
              <button type="button" className="dvalue" data-first onClick={() => void copy("username")}>
                {item.username}
              </button>
            </Row>
          )}
          {item.hasPassword && (
            <Row
              label="Password"
              copied={copied === "password"}
              drain={drain("password")}
              weak={isWeak(item)}
              reused={item.reused}
              actions={
                <>
                  <IconButton size="sm" icon={shown.password ? "eye-off" : "eye"} label={shown.password ? "Hide password" : "Show password"} onClick={() => password.current?.toggle()} />
                  <CopyButton label="Copy password" keys="Ctrl C" onClick={() => void copy("password")} />
                </>
              }
            >
              <Obscured ref={password} label="Password" reveal={revealPassword} width={SECRET_WIDTH} hideAfter={HIDE_AFTER} onShownChange={onPasswordShown} onError={fail} />
            </Row>
          )}
          {item.hasOtp && <OtpRow id={item.id} copied={copied === "otp"} drain={drain("otp")} onCopy={() => void copy("otp")} onError={fail} />}
          {item.urls.length > 0 && (
            <Row label={item.urls.length > 1 ? "Websites" : "Website"} actions={<IconButton size="sm" icon="external" label="Open website" onClick={() => void api.openSite({ id: item.id }).catch(fail)} />}>
              <div className="durls">
                {item.urls.map((u, i) => (
                  <span key={u + i} className="durl" title={u}>
                    {i === 0 && primaryUrl ? (
                      <button type="button" className="dvalue" onClick={() => void api.openSite({ id: item.id }).catch(fail)}>
                        {prettyUrl(u)}
                      </button>
                    ) : (
                      prettyUrl(u)
                    )}
                  </span>
                ))}
              </div>
            </Row>
          )}
          {item.hasNotes && (
            <Row
              label="Notes"
              copied={copied === "notes"}
              drain={drain("notes")}
              actions={
                <>
                  <IconButton size="sm" icon={shown.notes ? "eye-off" : "eye"} label={shown.notes ? "Hide notes" : "Show notes"} onClick={() => notes.current?.toggle()} />
                  <CopyButton label="Copy notes" onClick={() => void copy("notes")} />
                </>
              }
            >
              <Obscured ref={notes} label="Notes" reveal={revealNotes} width={SECRET_WIDTH} hideAfter={HIDE_AFTER} onShownChange={onNotesShown} onError={fail} render={(v) => <span className="dnotes">{v}</span>} />
            </Row>
          )}
        </div>

        <footer className="detail-meta">
          {item.passwordUpdatedAt && (
            <p>
              Password changed {ago(item.passwordUpdatedAt)}
              {item.historyCount > 0 && <History id={item.id} count={item.historyCount} onError={fail} />}
            </p>
          )}
          <p>
            Created {date(item.createdAt)}
            {item.updatedAt - item.createdAt > 60_000 && <> · Edited {ago(item.updatedAt)}</>}
          </p>
        </footer>
      </div>
    </div>
  );
}

function prettyUrl(u: string): string {
  try {
    const url = new URL(u);
    const path = url.pathname === "/" ? "" : url.pathname;
    return `${url.protocol === "http:" ? "http://" : ""}${url.host.replace(/^www\./, "")}${path}`;
  } catch {
    return u;
  }
}

interface RowProps {
  label: string;
  children: ReactNode;
  actions?: ReactNode;
  copied?: boolean;
  drain?: { clearsAt: number; seconds: number } | null;
  weak?: boolean;
  reused?: boolean;
}

function Row({ label, children, actions, copied, drain, weak, reused }: RowProps) {
  const left = drain ? Math.max(0, drain.clearsAt - Date.now()) : 0;
  return (
    <div className={copied ? "drow is-copied" : "drow"}>
      <span className="drow-label" aria-live="polite">
        {copied ? "Copied" : label}
      </span>
      <div className="drow-value">
        {children}
        {(weak || reused) && (
          <span className="drow-marks">
            {weak && <span className="drow-mark">Weak</span>}
            {reused && <span className="drow-mark is-reused">Reused</span>}
          </span>
        )}
      </div>
      <div className="drow-actions">{actions}</div>
      {copied && drain && left > 0 && (
        <span
          className="drow-drain"
          key={drain.clearsAt}
          style={{ animationDuration: `${left}ms`, transform: `scaleX(${left / (drain.seconds * 1000)})` }}
          aria-hidden
        />
      )}
    </div>
  );
}

function CopyButton({ label, keys, onClick }: { label: string; keys?: string; onClick: () => void }) {
  return <IconButton size="sm" icon="copy" label={label} keys={keys} onClick={onClick} />;
}

interface OtpRowProps {
  id: string;
  copied: boolean;
  drain: { clearsAt: number; seconds: number } | null;
  onCopy: () => void;
  onError: (e: unknown) => void;
}

/** Shows the current code. If the app wants the authenticator first, it waits for a click. */
function OtpRow({ id, copied, drain, onCopy, onError }: OtpRowProps) {
  const guard = useGuard();
  const [otp, setOtp] = useState<Otp | null>(null);
  const [gated, setGated] = useState(false);

  const load = useCallback(
    async (ask: boolean) => {
      try {
        const next = ask ? await guard(() => api.otp({ id })) : await api.otp({ id });
        setOtp(next);
        setGated(false);
      } catch (e) {
        if (isCode(e, "code_required")) setGated(true);
        else onError(e);
      }
    },
    [guard, id, onError],
  );

  useEffect(() => {
    void load(false);
    return () => setOtp(null);
  }, [load]);

  return (
    <Row label="Code" copied={copied} drain={drain} actions={<CopyButton label="Copy code" onClick={onCopy} />}>
      {otp ? (
        <button type="button" className="dvalue dotp" onClick={onCopy} aria-label={`Code ${otp.code}. Click to copy.`}>
          <OtpCode code={otp.code} period={otp.period} expiresAt={otp.expiresAt} onExpire={() => void load(false)} />
        </button>
      ) : gated ? (
        <button type="button" className="dvalue dmuted" onClick={() => void load(true)}>
          Show code
        </button>
      ) : (
        <span className="dvalue dmuted" aria-hidden>
          <span className="dotp-skeleton" />
        </span>
      )}
    </Row>
  );
}

interface HistoryProps {
  id: string;
  count: number;
  onError: (e: unknown) => void;
}

/** Old passwords, shown only while open, gone on blur, after 30 s and on close. */
function History({ id, count, onError }: HistoryProps) {
  const guard = useGuard();
  const [entries, setEntries] = useState<HistoryEntry[] | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!entries) return;
    const hide = () => setEntries(null);
    const t = window.setTimeout(hide, HIDE_AFTER);
    window.addEventListener("blur", hide);
    return () => {
      window.clearTimeout(t);
      window.removeEventListener("blur", hide);
    };
  }, [entries]);

  const open = async () => {
    if (entries) return setEntries(null);
    setBusy(true);
    try {
      setEntries(await guard(() => api.revealHistory({ id })));
    } catch (e) {
      onError(e);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {" · "}
      <button type="button" className="meta-link" aria-expanded={!!entries} onClick={() => void open()} disabled={busy}>
        {entries ? "Hide history" : `History (${count})`}
      </button>
      {entries && (
        <span className="history" role="region" aria-label="Password history">
          {entries.map((h, i) => (
            <span key={i} className="history-row">
              <PasswordText value={h.password} className="history-pw" />
              <span className="history-when">until {date(h.replacedAt)}</span>
            </span>
          ))}
        </span>
      )}
    </>
  );
}
