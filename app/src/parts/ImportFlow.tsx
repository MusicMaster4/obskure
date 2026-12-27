import { Button, Icon, Toggle } from "@obskure/ui";
import { useState } from "react";
import { api, type ImportPreview } from "../lib/api";
import { errorText } from "../lib/errors";
import { plural } from "../lib/format";
import "./ImportFlow.css";

interface ImportFlowProps {
  /** Right after the logins are in. */
  onAdded?: (added: number) => void;
  onDone?: (added: number) => void;
  doneLabel?: string;
}

/** Pick a CSV, see what it holds, optionally delete it after. */
export function ImportFlow({ onAdded, onDone, doneLabel }: ImportFlowProps) {
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [deleteFile, setDeleteFile] = useState(true);
  const [busy, setBusy] = useState<"pick" | "import" | null>(null);
  const [added, setAdded] = useState<number | null>(null);
  const [error, setError] = useState<unknown>(null);

  const pick = async () => {
    setBusy("pick");
    setError(null);
    try {
      const p = await api.importPick();
      if (p) {
        setPreview(p);
        // Rows that stay behind live only in that file, so it is kept unless asked.
        setDeleteFile(p.skipped.length === 0);
      }
    } catch (e) {
      setError(e);
    } finally {
      setBusy(null);
    }
  };

  const commit = async () => {
    setBusy("import");
    setError(null);
    try {
      const r = await api.importCommit({ deleteFile });
      setAdded(r.added);
      setPreview(null);
      onAdded?.(r.added);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(null);
    }
  };

  const fileName = preview?.file.split(/[\\/]/).pop() ?? "";

  return (
    <div className="import">
      {added !== null ? (
        <div className="import-done">
          <p className="import-added">
            <Icon name="check" size={18} />
            Added {plural(added, "login")}.
          </p>
          {onDone && (
            <Button variant="primary" onClick={() => onDone(added)}>
              {doneLabel ?? "Done"}
            </Button>
          )}
        </div>
      ) : preview ? (
        <div className="import-preview">
          <div className="import-file">
            <Icon name="note" size={18} />
            <div className="import-file-text">
              <span className="import-name" title={preview.file}>
                {fileName}
              </span>
              <span className="import-source">From {preview.source}</span>
            </div>
            <Button size="sm" variant="quiet" onClick={() => void pick()} disabled={!!busy}>
              Change
            </Button>
          </div>
          <dl className="import-counts">
            <div>
              <dt>New</dt>
              <dd>{preview.fresh}</dd>
            </div>
            <div>
              <dt>Already saved</dt>
              <dd>{preview.duplicates}</dd>
            </div>
            <div>
              <dt>In the file</dt>
              <dd>{preview.total}</dd>
            </div>
          </dl>
          {preview.skipped.length > 0 && (
            <div className="import-skipped" role="note">
              <p className="import-skipped-head">
                <Icon name="warning" size={16} />
                {preview.skipped.length === 1 ? "1 row can't be stored" : `${preview.skipped.length} rows can't be stored`}
              </p>
              <ul className="import-skipped-names">
                {preview.skipped.map((name, i) => (
                  <li key={i}>{name}</li>
                ))}
              </ul>
            </div>
          )}
          <label className="import-delete">
            <span>
              Delete the file afterwards
              <small>{preview.skipped.length > 0 ? "Keep it to copy those rows by hand." : "It holds your passwords in plain text."}</small>
            </span>
            <Toggle checked={deleteFile} onChange={setDeleteFile} label="Delete the file afterwards" />
          </label>
          <div className="actions">
            <Button variant="primary" onClick={() => void commit()} busy={busy === "import"} disabled={preview.fresh === 0}>
              {preview.fresh === 0 ? "Nothing new" : `Import ${plural(preview.fresh, "login")}`}
            </Button>
          </div>
        </div>
      ) : (
        <Button variant="primary" icon="import" onClick={() => void pick()} busy={busy === "pick"}>
          Choose CSV file
        </Button>
      )}
      {error ? (
        <p className="error-text" role="alert">
          {errorText(error)}
        </p>
      ) : null}
    </div>
  );
}
