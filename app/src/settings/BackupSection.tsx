import { Button, useToast } from "@obskure/ui";
import { useState } from "react";
import { api } from "../lib/api";
import { errorText } from "../lib/errors";
import { useEscape } from "../lib/hooks";
import { ImportFlow } from "../parts/ImportFlow";
import { SettingGroup, SettingRow } from "./Row";

export function BackupSection({ onDeleted }: { onDeleted: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [importing, setImporting] = useState(false);
  useEscape(importing, () => setImporting(false));

  const exportCopy = async () => {
    setBusy(true);
    try {
      if (await api.exportBackup()) toast.show({ text: "Encrypted copy saved", tone: "good" });
    } catch (e) {
      toast.show({ text: errorText(e), tone: "bad" });
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <SettingGroup title="Copies">
        <SettingRow title="Automatic" hint="Every save keeps the previous vault in the backups folder: the newest 20, and one a day for 30 days." />
        <SettingRow title="Export an encrypted copy" hint="Opens with your master password and recovery key, on any computer.">
          <Button size="sm" icon="export" onClick={() => void exportCopy()} busy={busy}>
            Export
          </Button>
        </SettingRow>
      </SettingGroup>
      <SettingGroup title="Bring logins in">
        <SettingRow title="Import a CSV file" hint="From a browser or another password manager." below={importing ? <ImportFlow onDone={() => setImporting(false)} /> : undefined}>
          <Button size="sm" icon="import" onClick={() => setImporting((v) => !v)} aria-expanded={importing}>
            {importing ? "Close" : "Import"}
          </Button>
        </SettingRow>
      </SettingGroup>
      <SettingGroup title="Deleted items">
        <SettingRow title="Recently deleted" hint="Kept for 30 days, then removed for good.">
          <Button size="sm" onClick={onDeleted}>
            Show
          </Button>
        </SettingRow>
      </SettingGroup>
    </>
  );
}
