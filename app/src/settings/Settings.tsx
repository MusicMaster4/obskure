import { Icon, type IconName } from "@obskure/ui";
import { useEffect, useState } from "react";
import { api, type AppState, type Settings as SettingsData } from "../lib/api";
import type { Section } from "../lib/nav";
import { BackupSection } from "./BackupSection";
import { BrowserSection } from "./BrowserSection";
import { SecuritySection } from "./SecuritySection";
import { UpdatesSection } from "./UpdatesSection";
import "./Settings.css";

const SECTIONS: Array<{ id: Section; label: string; icon: IconName }> = [
  { id: "security", label: "Security", icon: "lock" },
  { id: "browser", label: "Browser", icon: "browser" },
  { id: "backup", label: "Backup", icon: "folder" },
  { id: "updates", label: "Updates", icon: "update" },
];

interface SettingsProps {
  state: AppState;
  section: Section;
  onSection: (s: Section) => void;
  onDeleted: () => void;
}

export type Patch = (patch: Partial<SettingsData>) => Promise<void>;

export function Settings({ state, section, onSection, onDeleted }: SettingsProps) {
  const [settings, setSettings] = useState<SettingsData | null>(null);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    api.getSettings().then(setSettings, setError);
  }, []);

  const patch: Patch = async (p) => {
    const before = settings;
    if (settings) setSettings({ ...settings, ...p });
    try {
      setSettings(await api.setSettings({ patch: p }));
    } catch (e) {
      setSettings(before);
      throw e;
    }
  };

  return (
    <div className="pane settings">
      <nav className="settings-nav" aria-label="Settings">
        <h1 className="page-title settings-title">Settings</h1>
        {SECTIONS.map((s) => (
          <button key={s.id} type="button" className={section === s.id ? "snav is-current" : "snav"} aria-current={section === s.id ? "page" : undefined} onClick={() => onSection(s.id)}>
            <Icon name={s.icon} size={17} />
            {s.label}
          </button>
        ))}
      </nav>
      <div className="settings-body pane-scroll">
        <div className="settings-inner screen-enter" key={section}>
          {!settings ? (
            error ? <p className="error-text">Settings could not be read.</p> : null
          ) : section === "security" ? (
            <SecuritySection state={state} settings={settings} patch={patch} />
          ) : section === "browser" ? (
            <BrowserSection settings={settings} patch={patch} />
          ) : section === "backup" ? (
            <BackupSection onDeleted={onDeleted} />
          ) : (
            <UpdatesSection state={state} settings={settings} patch={patch} />
          )}
        </div>
      </div>
    </div>
  );
}
