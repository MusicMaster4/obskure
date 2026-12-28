/**
 * The contract between the UI and the Rust backend.
 *
 * Every function maps to one Tauri command of the same name in snake_case.
 * Arguments are passed as a single object with these exact keys (camelCase).
 * Commands reject with an `ApiError`.
 */
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";

export type Phase = "onboarding" | "locked" | "code" | "unlocked";
export type Channel = "stable" | "testing";

export interface AppState {
  phase: Phase;
  version: string;
  channel: Channel;
  /** What the device secret is sealed with. */
  sealedBy: "tpm" | "dpapi";
  /** Epoch ms of the next auto-lock if nothing is touched. Null when not unlocked. */
  lockAt: number | null;
  lockSeconds: number;
  /** Epoch ms before which unlocking is refused. */
  retryAt: number | null;
  /** The vault belongs to another computer: only the recovery key opens it. */
  needsRecovery: boolean;
  /** Changes are not reaching the disk (full, read-only or held open). Clears itself when a save works. */
  saveFailed: boolean;
  /** Set when the app locked itself because a browser asked for many logins in a short time. */
  lockedByGuard: boolean;
  trustedUntil: number | null;
  phoneLinked: boolean;
  phoneLockPending: boolean;
}

export type ErrorCode =
  | "wrong_password"
  | "wrong_code"
  | "wrong_recovery_key"
  | "wrong_answer"
  | "throttled"
  | "code_required"
  | "locked"
  | "expired"
  | "weak_password"
  | "not_found"
  | "invalid"
  | "corrupt"
  | "no_gh"
  | "offline"
  | "bad_signature"
  | "io";

export interface ApiError {
  code: ErrorCode;
  retryAt?: number;
  /** Attempts left before going back a step. */
  left?: number;
}

export interface Strength {
  /** 0 to 4. A master password needs 3. */
  score: 0 | 1 | 2 | 3 | 4;
  /** Short and human: "3 hours", "centuries". */
  crackTime: string;
  hint: string | null;
}

export interface Enrollment {
  /** Base32 secret in groups of 4. */
  secret: string;
  /** QR matrix, one string of 0 and 1 per row, no quiet zone. */
  qr: string[];
}

export interface RecoveryKey {
  /** Eight groups of four characters. */
  groups: string[];
  /** Indexes of the two groups `setupFinish` wants back. */
  ask: [number, number];
}

export type ItemKind = "login" | "note";

export interface ItemSummary {
  id: string;
  kind: ItemKind;
  title: string;
  username: string;
  urls: string[];
  /** Host of the first url without `www.`, or "". */
  host: string;
  favorite: boolean;
  hasPassword: boolean;
  hasOtp: boolean;
  hasNotes: boolean;
  historyCount: number;
  /** Null without a password. */
  strength: 0 | 1 | 2 | 3 | 4 | null;
  reused: boolean;
  createdAt: number;
  updatedAt: number;
  passwordUpdatedAt: number | null;
  deletedAt: number | null;
}

export interface ItemInput {
  id?: string;
  kind: ItemKind;
  title: string;
  username: string;
  urls: string[];
  favorite: boolean;
  /** For all three: undefined keeps the stored value, null or "" removes it. */
  password?: string | null;
  /** Base32 secret or a full otpauth:// link. */
  otp?: string | null;
  notes?: string | null;
}

export type SecretField = "password" | "notes" | "otp" | "history";
export type CopyField = "username" | "password" | "otp" | "notes";

export interface HistoryEntry {
  password: string;
  replacedAt: number;
}

export interface Otp {
  code: string;
  period: number;
  /** Epoch ms when this code stops working. */
  expiresAt: number;
}

export interface GeneratorOptions {
  mode: "random" | "words";
  length: number;
  upper: boolean;
  digits: boolean;
  symbols: boolean;
  /** Leave out 0 O l 1 I. */
  readable: boolean;
  words: number;
  separator: string;
}

export interface Generated {
  value: string;
  bits: number;
  strength: Strength;
}

export interface Health {
  /** 0 to 100. 100 for an empty vault. */
  score: number;
  weak: string[];
  /** Groups of item ids sharing a password. */
  reused: string[][];
  /** Password older than a year. */
  old: string[];
  /** Saved with an http address. */
  insecure: string[];
}

export interface ImportPreview {
  file: string;
  source: string;
  total: number;
  fresh: number;
  duplicates: number;
  /** Rows that cannot be stored, as their title or "Row 12". The rest still imports. */
  skipped: string[];
}

/** A password Obskure generated, kept for 30 days so it cannot get lost. */
export interface GeneratedEntry {
  id: string;
  /** Site it was made for. "" when made in the app. */
  host: string;
  createdAt: number;
}

export interface Settings {
  /** Minutes without input. 1 to 240. */
  autoLockMinutes: number;
  /** When a reveal or copy asks for the authenticator code again. */
  codeForSecrets: "always" | "five_minutes" | "unlock_only";
  /** 10 to 120, or 0 to never clear it. */
  clipboardSeconds: number;
  /** Fill on page load, exact address only. */
  autofill: boolean;
  /** Save new logins from the browser without asking. */
  autoSave: boolean;
  /** Offered when signing up somewhere. "" when not set. */
  defaultEmail: string;
  launchAtLogin: boolean;
  autoUpdate: boolean;
}

export interface Browser {
  id: string;
  name: string;
  connected: boolean;
  lastSeen: number | null;
}

export interface BrowserStatus {
  browsers: Browser[];
  /** Folder to load in Chrome. */
  extensionPath: string;
  extensionVersion: string;
  /** Set while an extension waits for approval. */
  pending: { browser: string; code: string; expiresAt: number } | null;
}

export type UpdateStatus =
  | { state: "idle" | "checking" | "current"; checkedAt: number | null }
  | { state: "available"; version: string; notes: string }
  | { state: "downloading"; version: string }
  | { state: "installing"; version: string }
  | { state: "error"; code: ErrorCode };

export interface Events {
  state: AppState;
  /** Any change to items. Reload the list. */
  items: null;
  browser: BrowserStatus;
  /** Null when cleared, or when it no longer will be. */
  clipboard: { clearsAt: number; seconds: number } | null;
  update: UpdateStatus;
  /** Another window or the extension asked to show an item. */
  open: { id: string };
}

export interface Api {
  getState(): Promise<AppState>;

  strength(a: { password: string }): Promise<Strength>;
  setupBegin(a: { password: string }): Promise<Enrollment>;
  setupConfirm(a: { code: string }): Promise<RecoveryKey>;
  /** Writes the vault and leaves it unlocked. */
  setupFinish(a: { answers: [string, string] }): Promise<void>;
  setupCancel(): Promise<void>;

  /** Opens a file dialog. Null when cancelled. */
  pickVault(): Promise<string | null>;
  /** `path` null recovers the vault already on this computer. */
  recoverBegin(a: { path: string | null; password: string; recoveryKey: string }): Promise<Enrollment>;
  recoverConfirm(a: { code: string }): Promise<void>;

  unlock(a: { password: string }): Promise<void>;
  linkPhone(a: { password: string; code: string }): Promise<{ qr: string[] }>;
  unlinkPhone(a?: { cancelOnly: boolean }): Promise<void>;
  verifyCode(a: { code: string; remember?: boolean }): Promise<void>;
  lock(): Promise<void>;
  /** After `code_required`, before trying again. */
  confirmCode(a: { code: string }): Promise<void>;

  listItems(): Promise<ItemSummary[]>;
  reveal(a: { id: string; field: "password" | "notes" | "otp" }): Promise<string>;
  revealHistory(a: { id: string }): Promise<HistoryEntry[]>;
  otp(a: { id: string }): Promise<Otp>;
  copy(a: { id: string; field: CopyField }): Promise<void>;
  /** For generated values. Same clearing rules. Also kept in the recent passwords. */
  copyText(a: { value: string }): Promise<void>;
  /** Newest first, at most 50. */
  listGenerated(): Promise<GeneratedEntry[]>;
  /** May ask for the code again, like `reveal`. */
  revealGenerated(a: { id: string }): Promise<string>;
  copyGenerated(a: { id: string }): Promise<void>;
  clearGenerated(): Promise<void>;
  saveItem(a: { item: ItemInput }): Promise<ItemSummary>;
  deleteItem(a: { id: string }): Promise<void>;
  restoreItem(a: { id: string }): Promise<void>;
  purgeItem(a: { id: string }): Promise<void>;
  openSite(a: { id: string }): Promise<void>;

  generate(a: { options: GeneratorOptions }): Promise<Generated>;
  health(): Promise<Health>;

  /** Opens a file dialog and reads it. Null when cancelled. */
  importPick(): Promise<ImportPreview | null>;
  importCommit(a: { deleteFile: boolean }): Promise<{ added: number }>;
  /** Saves an encrypted copy. False when cancelled. */
  exportBackup(): Promise<boolean>;

  getSettings(): Promise<Settings>;
  /** Rejects with `code_required` when `codeForSecrets` gets less strict. */
  setSettings(a: { patch: Partial<Settings> }): Promise<Settings>;
  changeMaster(a: { current: string; next: string; code: string }): Promise<void>;
  /** `code` is from the current authenticator. Without the phone, recovery is the way. */
  resetAuthenticatorBegin(a: { password: string; code: string }): Promise<Enrollment>;
  resetAuthenticatorConfirm(a: { code: string }): Promise<void>;
  /** Replaces the recovery key. The old one stops working. */
  newRecoveryKey(a: { password: string; code: string }): Promise<{ groups: string[] }>;
  printRecoveryKey(a: { groups: string[] }): Promise<void>;

  browserStatus(): Promise<BrowserStatus>;
  openExtensionsPage(): Promise<void>;
  openExtensionFolder(): Promise<void>;
  copyExtensionPath(): Promise<void>;
  answerPairing(a: { allow: boolean }): Promise<void>;
  forgetBrowser(a: { id: string }): Promise<void>;

  updateStatus(): Promise<UpdateStatus>;
  updateCheck(): Promise<UpdateStatus>;
  updateInstall(): Promise<void>;
}

export interface Backend {
  invoke(command: string, args?: Record<string, unknown>): Promise<unknown>;
  listen<K extends keyof Events>(event: K, handler: (payload: Events[K]) => void): Promise<() => void>;
}

const native: Backend = {
  invoke: (command, args) => tauriInvoke(command, args),
  listen: (event, handler) => tauriListen(event, (e) => handler(e.payload as never)),
};

let backend = native;
/** Used by the browser preview and tests. Production builds never call it. */
export function useBackend(next: Backend): void {
  backend = next;
}

const snake = (name: string) => name.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);

export const api = new Proxy({} as Api, {
  get: (_t, name: string) => (args?: Record<string, unknown>) => backend.invoke(snake(name), args),
});

export function on<K extends keyof Events>(event: K, handler: (payload: Events[K]) => void): Promise<() => void> {
  return backend.listen(event, handler);
}

export function isApiError(e: unknown): e is ApiError {
  return typeof e === "object" && e !== null && typeof (e as ApiError).code === "string";
}
