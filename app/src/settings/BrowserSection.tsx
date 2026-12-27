import { Button, IconButton, Toggle, useToast } from "@obskure/ui";
import { useEffect, useState } from "react";
import { api, type BrowserStatus, type Settings } from "../lib/api";
import { errorText } from "../lib/errors";
import { ago } from "../lib/format";
import { useEscape, useEvent } from "../lib/hooks";
import { BrowserSetup } from "../parts/BrowserSetup";
import { DefaultEmail } from "./DefaultEmail";
import { useSettingError, type Patch } from "./Settings";
import { SettingGroup, SettingRow } from "./Row";

export function BrowserSection({ settings, patch }: { settings: Settings; patch: Patch }) {
  const toast = useToast();
  const [status, setStatus] = useState<BrowserStatus | null>(null);
  const [setup, setSetup] = useState(false);
  useEvent("browser", setStatus);
  useEscape(setup, () => setSetup(false));
  useEffect(() => {
    api.browserStatus().then((s) => setStatus((prev) => prev ?? s), () => {});
  }, []);

  const fail = (e: unknown) => toast.show({ text: errorText(e), tone: "bad" });
  const failed = useSettingError();
  const browsers = status?.browsers ?? [];

  return (
    <>
      <SettingGroup title="On websites">
        <SettingRow title="Save logins automatically" hint="After you sign in or sign up. Undo appears on the page.">
          <Toggle checked={settings.autoSave} onChange={(v) => void patch({ autoSave: v }).catch(failed)} label="Save logins automatically" />
        </SettingRow>
        <SettingRow title="Fill when a page opens" hint="Only on the exact address, and only when one login matches. Never submits.">
          <Toggle checked={settings.autofill} onChange={(v) => void patch({ autofill: v }).catch(failed)} label="Fill when a page opens" />
        </SettingRow>
        <DefaultEmail value={settings.defaultEmail} patch={patch} />
        <SettingRow title="Shortcut" hint="Fill a login or sign up. Change it in Chrome.">
          <span className="srow-keys">
            <kbd>Ctrl</kbd>
            <kbd>Shift</kbd>
            <kbd>L</kbd>
          </span>
        </SettingRow>
      </SettingGroup>

      <SettingGroup title="Connected">
        {browsers.length === 0 && <SettingRow title="No browser yet" hint="Set one up below." />}
        {browsers.map((b) => (
          <SettingRow key={b.id} title={b.name} hint={b.connected ? "Connected now" : b.lastSeen ? `Last seen ${ago(b.lastSeen)}` : "Not seen yet"}>
            <span className={b.connected ? "status-dot is-on" : "status-dot"} aria-hidden />
            <IconButton size="sm" icon="trash" tone="bad" label={`Forget ${b.name}`} onClick={() => void api.forgetBrowser({ id: b.id }).catch(fail)} />
          </SettingRow>
        ))}
      </SettingGroup>

      <SettingGroup title="Extension">
        <SettingRow title="Folder" hint={<span className="mono srow-path">{status?.extensionPath ?? " "}</span>}>
          <IconButton size="sm" icon="copy" label="Copy folder path" onClick={() => void api.copyExtensionPath().catch(fail)} />
          <IconButton size="sm" icon="folder" label="Open folder" onClick={() => void api.openExtensionFolder().catch(fail)} />
        </SettingRow>
        <SettingRow title="Version" hint="Updates with the app.">
          <span className="mono note">{status?.extensionVersion ?? ""}</span>
        </SettingRow>
        <SettingRow title="Add a browser" hint="Chrome, Edge, Brave, Chromium or Vivaldi." below={setup ? <BrowserSetup /> : undefined}>
          <Button size="sm" onClick={() => setSetup((s) => !s)} aria-expanded={setup}>
            {setup ? "Close" : "Set up"}
          </Button>
        </SettingRow>
      </SettingGroup>
    </>
  );
}
