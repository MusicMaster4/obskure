import { Button, Toggle, useToast } from "@obskure/ui";
import { useState } from "react";
import { api, type AppState, type Settings } from "../lib/api";
import { errorText } from "../lib/errors";
import { ago } from "../lib/format";
import { useUpdateStatus } from "../lib/update";
import { useSettingError, type Patch } from "./Settings";
import { SettingGroup, SettingRow } from "./Row";

export function UpdatesSection({ state, settings, patch }: { state: AppState; settings: Settings; patch: Patch }) {
  const toast = useToast();
  const [status, setStatus] = useUpdateStatus();
  const [busy, setBusy] = useState(false);
  const fail = (e: unknown) => toast.show({ text: errorText(e), tone: "bad" });
  const failed = useSettingError();

  const check = async () => {
    setBusy(true);
    try {
      setStatus(await api.updateCheck());
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const install = async () => {
    setBusy(true);
    try {
      await api.updateInstall();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  let title = "Checking";
  let hint: string | undefined;
  let control = null;
  if (status) {
    switch (status.state) {
      case "idle":
      case "current":
        title = status.state === "current" ? "Up to date" : "Not checked yet";
        hint = status.checkedAt ? `Checked ${ago(status.checkedAt)}` : undefined;
        control = (
          <Button size="sm" icon="refresh" onClick={() => void check()} busy={busy}>
            Check now
          </Button>
        );
        break;
      case "checking":
        title = "Checking";
        control = <Button size="sm" busy>Check now</Button>;
        break;
      case "available":
        title = `Version ${status.version} is ready`;
        hint = "Obskure locks and restarts to install it.";
        control = (
          <Button size="sm" variant="primary" icon="download" onClick={() => void install()} busy={busy}>
            Update
          </Button>
        );
        break;
      case "downloading":
        title = `Downloading ${status.version}`;
        hint = "Checked against the release signature before it runs.";
        control = <span className="wait-dither" aria-hidden />;
        break;
      case "installing":
        title = `Installing ${status.version}`;
        hint = "Obskure will close and open again.";
        control = <span className="wait-dither" aria-hidden />;
        break;
      case "error":
        title = "Couldn't update";
        hint = errorText({ code: status.code });
        control = (
          <Button size="sm" icon="refresh" onClick={() => void check()} busy={busy}>
            Try again
          </Button>
        );
        break;
    }
  }

  return (
    <>
      <SettingGroup title="This version">
        <SettingRow title={`Obskure ${state.version}`} hint={state.channel === "testing" ? "Testing channel: early builds." : "Stable channel."} />
        <SettingRow title={title} hint={hint}>
          {control}
        </SettingRow>
        {status?.state === "available" && status.notes && (
          <div className="update-notes">
            {status.notes.split("\n").map((line, i) => (
              <p key={i}>{line}</p>
            ))}
          </div>
        )}
      </SettingGroup>
      <SettingGroup title="Automatic">
        <SettingRow title="Check for updates" hint="At start and every 6 hours. Installs only when you click Update.">
          <Toggle checked={settings.autoUpdate} onChange={(v) => void patch({ autoUpdate: v }).catch(failed)} label="Check for updates" />
        </SettingRow>
        <SettingRow title="Start with Windows" hint="Opens locked when you sign in.">
          <Toggle checked={settings.launchAtLogin} onChange={(v) => void patch({ launchAtLogin: v }).catch(failed)} label="Start with Windows" />
        </SettingRow>
      </SettingGroup>
    </>
  );
}
