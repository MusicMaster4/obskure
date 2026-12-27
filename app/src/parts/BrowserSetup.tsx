import { Button, Icon } from "@obskure/ui";
import { useEffect, useState } from "react";
import { api, type BrowserStatus } from "../lib/api";
import { errorText } from "../lib/errors";
import { useEvent } from "../lib/hooks";
import { PairingCode } from "./Pairing";
import "./BrowserSetup.css";

/** Three steps for Chrome, each with a button that does it, then the pairing code right here. */
export function BrowserSetup({ onConnected }: { onConnected?: () => void }) {
  const [status, setStatus] = useState<BrowserStatus | null>(null);
  const [copied, setCopied] = useState(false);
  const [opened, setOpened] = useState(false);
  const [error, setError] = useState<unknown>(null);

  useEvent("browser", setStatus);
  useEffect(() => {
    let live = true;
    api.browserStatus().then((s) => live && setStatus((prev) => prev ?? s), setError);
    return () => {
      live = false;
    };
  }, []);

  const connected = status?.browsers.find((b) => b.connected);
  useEffect(() => {
    if (connected) onConnected?.();
  }, [connected, onConnected]);

  const run = async (action: () => Promise<void>, done: () => void) => {
    setError(null);
    try {
      await action();
      done();
    } catch (e) {
      setError(e);
    }
  };

  return (
    <div className="bsetup">
      <ol className="bsetup-steps">
        <li className={opened ? "bsetup-step is-done" : "bsetup-step"}>
          <span className="bsetup-n">1</span>
          <div className="bsetup-body">
            <p>Open Chrome's extensions page and turn on Developer mode.</p>
            <Button size="sm" icon="external" onClick={() => void run(() => api.openExtensionsPage(), () => setOpened(true))}>
              Open extensions
            </Button>
          </div>
        </li>
        <li className={copied ? "bsetup-step is-done" : "bsetup-step"}>
          <span className="bsetup-n">2</span>
          <div className="bsetup-body">
            <p>Choose Load unpacked and paste this folder.</p>
            <div className="bsetup-path">
              <span className="mono" title={status?.extensionPath}>
                {status?.extensionPath ?? " "}
              </span>
              <Button size="sm" icon={copied ? "check" : "copy"} onClick={() => void run(() => api.copyExtensionPath(), () => setCopied(true))}>
                {copied ? "Copied" : "Copy path"}
              </Button>
            </div>
          </div>
        </li>
        <li className={connected ? "bsetup-step is-done" : "bsetup-step"}>
          <span className="bsetup-n">3</span>
          <div className="bsetup-body">
            {connected ? (
              <p className="bsetup-ok">
                <Icon name="check" size={16} />
                Connected to {connected.name}.
              </p>
            ) : status?.pending ? (
              <PairingCode pending={status.pending} onError={setError} />
            ) : (
              <p className="bsetup-wait">
                <span className="wait-dither" aria-hidden />
                Waiting for the extension
              </p>
            )}
          </div>
        </li>
      </ol>
      {error ? (
        <p className="error-text" role="alert">
          {errorText(error)}
        </p>
      ) : null}
    </div>
  );
}
