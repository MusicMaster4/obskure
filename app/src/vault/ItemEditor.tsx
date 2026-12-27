import { Button, Field, Glyph, Icon, IconButton, TextArea, useToast } from "@obskure/ui";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { api, type ItemInput, type ItemKind, type ItemSummary } from "../lib/api";
import { Cancelled, errorText, isCode } from "../lib/errors";
import { useGuard } from "../lib/guard";
import { useEscape } from "../lib/hooks";

interface ItemEditorProps {
  /** Missing for a new item. */
  item?: ItemSummary;
  onCancel: () => void;
  onSaved: (item: ItemSummary) => void;
}

const hostOf = (url: string) => {
  try {
    return new URL(/^[a-z]+:\/\//i.test(url) ? url : `https://${url}`).hostname.replace(/^www\./, "");
  } catch {
    return "";
  }
};

/** "github.com" becomes "Github", a fair guess the user can change. */
const titleFromHost = (host: string) => {
  const parts = host.split(".");
  const name = parts.length > 2 && parts[parts.length - 2]!.length <= 3 ? parts[parts.length - 3]! : parts[parts.length - 2] ?? parts[0] ?? "";
  return name ? name[0]!.toUpperCase() + name.slice(1) : "";
};

const GENERATE = { mode: "random", length: 20, upper: true, digits: true, symbols: true, readable: true, words: 4, separator: "-" } as const;
/** How long the username has to rest before a password is suggested. */
const SETTLE_MS = 600;

export function ItemEditor({ item, onCancel, onSaved }: ItemEditorProps) {
  const guard = useGuard();
  const toast = useToast();
  const [kind, setKind] = useState<ItemKind>(item?.kind ?? "login");
  const [title, setTitle] = useState(item?.title ?? "");
  const [username, setUsername] = useState(item?.username ?? "");
  const [urls, setUrls] = useState<string[]>(item?.urls.length ? item.urls : [""]);
  const [favorite, setFavorite] = useState(item?.favorite ?? false);
  // undefined keeps what is stored; the backend never sends it unless asked.
  const [password, setPassword] = useState<string | undefined>(item?.hasPassword ? undefined : "");
  const [showPassword, setShowPassword] = useState(false);
  // A generated value: typing replaces it whole. Typed by hand: never suggested over.
  const [suggested, setSuggested] = useState(false);
  const [ownPassword, setOwnPassword] = useState(false);
  const [settled, setSettled] = useState("");
  const [otp, setOtp] = useState<string | null | undefined>(item?.hasOtp ? undefined : "");
  const [notes, setNotes] = useState<string | undefined>(item?.hasNotes ? undefined : "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ field: "title" | "otp" | "form"; text: string } | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const titleInput = useRef<HTMLInputElement>(null);
  const passwordInput = useRef<HTMLInputElement>(null);

  const host = hostOf(urls.find((u) => u.trim()) ?? "");
  const guessedTitle = titleFromHost(host);

  useEffect(() => {
    titleInput.current?.focus();
  }, []);

  useEffect(() => {
    const t = window.setTimeout(() => setSettled(username.trim()), SETTLE_MS);
    return () => window.clearTimeout(t);
  }, [username]);

  // A new login with a username and no password gets a strong one, ready to keep.
  const wantsSuggestion = !item && kind === "login" && !!settled && password === "" && !ownPassword;
  useEffect(() => {
    if (!wantsSuggestion) return;
    let live = true;
    api.generate({ options: { ...GENERATE } }).then(
      (g) => {
        if (!live) return;
        setPassword(g.value);
        setSuggested(true);
        setShowPassword(true);
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [wantsSuggestion]);

  useEscape(true, onCancel);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (document.querySelector("[role='dialog']")) return;
      if ((e.ctrlKey || e.metaKey) && (e.key.toLowerCase() === "s" || e.key === "Enter")) {
        e.preventDefault();
        form.current?.requestSubmit();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const generate = async () => {
    try {
      const g = await api.generate({ options: { ...GENERATE } });
      setPassword(g.value);
      setSuggested(true);
      setShowPassword(true);
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  const editNotes = async () => {
    if (!item) return;
    try {
      setNotes(await guard(() => api.reveal({ id: item.id, field: "notes" })));
    } catch (e) {
      if (!(e instanceof Cancelled)) toast.show({ text: errorText(e), tone: "bad" });
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy) return;
    const finalTitle = title.trim() || guessedTitle;
    if (!finalTitle) {
      setError({ field: "title", text: "Add a title." });
      titleInput.current?.focus();
      return;
    }
    const input: ItemInput = {
      id: item?.id,
      kind,
      title: finalTitle,
      username: kind === "login" ? username.trim() : "",
      urls: kind === "login" ? urls.map((u) => u.trim()).filter(Boolean) : [],
      favorite,
      password: kind === "login" ? password : item?.hasPassword ? null : undefined,
      otp: kind === "login" ? (otp === "" && !item?.hasOtp ? undefined : otp) : item?.hasOtp ? null : undefined,
      notes,
    };
    setBusy(true);
    setError(null);
    try {
      const saved = await guard(() => api.saveItem({ item: input }));
      onSaved(saved);
    } catch (err) {
      setBusy(false);
      if (err instanceof Cancelled) return;
      if (isCode(err, "invalid") && typeof otp === "string" && otp.trim()) setError({ field: "otp", text: "Use the key or the otpauth:// link from the site." });
      else setError({ field: "form", text: errorText(err) });
    }
  };

  return (
    <form ref={form} className="detail editor pane-scroll" onSubmit={submit} noValidate>
      <div className="detail-inner">
        <header className="detail-head">
          {host || title.trim() ? (
            <Glyph host={host} title={title || guessedTitle} size={52} />
          ) : (
            <span className="ob-glyph editor-glyph" aria-hidden>
              <Icon name={kind === "note" ? "note" : "key"} size={22} />
            </span>
          )}
          <div className="detail-titles">
            <input
              ref={titleInput}
              className="editor-title"
              aria-label="Title"
              placeholder={guessedTitle || (kind === "note" ? "Note title" : "Title")}
              value={title}
              onChange={(e) => (setTitle(e.target.value), setError(null))}
              aria-invalid={error?.field === "title" || undefined}
              spellCheck={false}
              autoComplete="off"
            />
            {error?.field === "title" ? <span className="editor-title-error">{error.text}</span> : null}
            {!item && (
              <div className="segmented" role="radiogroup" aria-label="Kind">
                {(["login", "note"] as const).map((k) => (
                  <button key={k} type="button" role="radio" aria-checked={kind === k} className={kind === k ? "is-on" : undefined} onClick={() => setKind(k)}>
                    {k === "login" ? "Login" : "Note"}
                  </button>
                ))}
              </div>
            )}
          </div>
          <div className="detail-actions">
            <IconButton icon={favorite ? "star-filled" : "star"} label={favorite ? "Remove from favorites" : "Add to favorites"} active={favorite} onClick={() => setFavorite((f) => !f)} />
          </div>
        </header>

        <div className="erows">
          {kind === "login" && (
            <>
              <Field label="Username" value={username} onChange={(e) => setUsername(e.target.value)} onBlur={() => setSettled(username.trim())} placeholder="Email or name" />
              {password === undefined ? (
                <Kept label="Password" onChange={() => (setPassword(""), requestAnimationFrame(() => passwordInput.current?.focus()))} changeLabel="Change" />
              ) : (
                <Field
                  ref={passwordInput}
                  label="Password"
                  type={showPassword ? "text" : "password"}
                  mono
                  value={password}
                  onChange={(e) => {
                    setPassword(e.target.value);
                    setSuggested(false);
                    setOwnPassword(true);
                  }}
                  // Selected whole, so typing or pasting replaces the suggestion.
                  onMouseDown={(e) => {
                    if (!suggested || document.activeElement === e.currentTarget) return;
                    e.preventDefault();
                    e.currentTarget.focus();
                  }}
                  onFocus={(e) => suggested && e.currentTarget.select()}
                  end={
                    <>
                      {suggested && <span className="pw-suggested">Suggested</span>}
                      <IconButton size="sm" icon={showPassword ? "eye-off" : "eye"} label={showPassword ? "Hide" : "Show"} onClick={() => setShowPassword((v) => !v)} />
                      <IconButton size="sm" icon="refresh" label="Generate" onClick={() => void generate()} />
                      {item?.hasPassword && <IconButton size="sm" icon="restore" label="Keep the current one" onClick={() => (setPassword(undefined), setShowPassword(false), setSuggested(false))} />}
                    </>
                  }
                />
              )}
              {otp === undefined ? (
                <Kept label="Authenticator key" onChange={() => setOtp("")} changeLabel="Change" onRemove={() => setOtp(null)} />
              ) : otp === null ? (
                <Kept label="Authenticator key" removed onChange={() => setOtp(undefined)} changeLabel="Keep it" />
              ) : (
                <Field
                  label="Authenticator key"
                  mono
                  value={otp}
                  onChange={(e) => (setOtp(e.target.value), setError(null))}
                  placeholder="Key or otpauth:// link"
                  error={error?.field === "otp" ? error.text : null}
                />
              )}
              <div className="ob-field">
                <span className="ob-field-label">{urls.length > 1 ? "Websites" : "Website"}</span>
                <div className="url-list">
                  {urls.map((u, i) => (
                    <Field
                      key={i}
                      aria-label={`Website ${i + 1}`}
                      value={u}
                      placeholder="example.com"
                      onChange={(e) => setUrls(urls.map((x, j) => (j === i ? e.target.value : x)))}
                      end={urls.length > 1 ? <IconButton size="sm" icon="minus" label="Remove website" onClick={() => setUrls(urls.filter((_, j) => j !== i))} /> : undefined}
                    />
                  ))}
                </div>
                <button type="button" className="link url-add" onClick={() => setUrls([...urls, ""])}>
                  Add website
                </button>
              </div>
            </>
          )}
          {notes === undefined ? (
            <Kept label="Notes" onChange={() => void editNotes()} changeLabel="Edit" />
          ) : (
            <TextArea label="Notes" value={notes} onChange={(e) => setNotes(e.target.value)} rows={kind === "note" ? 8 : 4} />
          )}
        </div>

        {error?.field === "form" && (
          <p className="error-text editor-error" role="alert">
            {error.text}
          </p>
        )}
        <div className="editor-actions">
          <Button type="submit" variant="primary" busy={busy}>
            {item ? "Save" : kind === "note" ? "Add note" : "Add login"}
          </Button>
          <Button variant="quiet" onClick={onCancel} disabled={busy}>
            Cancel
          </Button>
          <span className="editor-keys">
            <kbd>Ctrl S</kbd> save <kbd>Esc</kbd> cancel
          </span>
        </div>
      </div>
    </form>
  );
}

interface KeptProps {
  label: string;
  changeLabel: string;
  onChange: () => void;
  onRemove?: () => void;
  removed?: boolean;
}

/** A stored secret the editor leaves alone unless asked. */
function Kept({ label, changeLabel, onChange, onRemove, removed }: KeptProps) {
  return (
    <div className="ob-field">
      <span className="ob-field-label">{label}</span>
      <div className="kept">
        <span className={removed ? "kept-text is-removed" : "kept-text"}>{removed ? "Will be removed" : "Saved"}</span>
        <Button size="sm" variant="quiet" onClick={onChange}>
          {changeLabel}
        </Button>
        {onRemove && (
          <Button size="sm" variant="quiet" onClick={onRemove}>
            Remove
          </Button>
        )}
      </div>
    </div>
  );
}
