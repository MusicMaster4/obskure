import { Button, Moon, Resolve } from "@obskure/ui";
import { useState } from "react";
import { useEscape } from "../lib/hooks";
import { ImportFlow } from "../parts/ImportFlow";

interface EmptyVaultProps {
  onAdd: () => void;
  deletedCount: number;
  onDeleted: () => void;
}

export function EmptyVault({ onAdd, deletedCount, onDeleted }: EmptyVaultProps) {
  const [importing, setImporting] = useState(false);
  useEscape(importing, () => setImporting(false));
  return (
    <div className="empty">
      <Moon phase={0.2} cells={72} scale={2} shade="var(--shelf)" duration={0} />
      <Resolve as="h1" className="empty-title" text="Nothing here yet" />
      {importing ? (
        <div className="empty-import">
          <ImportFlow />
          <button type="button" className="link" onClick={() => setImporting(false)}>
            Back
          </button>
        </div>
      ) : (
        <div className="actions empty-actions">
          <Button variant="primary" icon="plus" onClick={onAdd}>
            Add login
          </Button>
          <Button icon="import" onClick={() => setImporting(true)}>
            Import
          </Button>
        </div>
      )}
      {deletedCount > 0 && !importing && (
        <button type="button" className="link empty-deleted" onClick={onDeleted}>
          {deletedCount} deleted
        </button>
      )}
    </div>
  );
}
