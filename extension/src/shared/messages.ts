/**
 * Runtime messages inside the extension. Content scripts live in the page's
 * renderer, so everything they send is checked as if the page wrote it.
 */
import { isBool, isId, isInt, isObj, isStr, onlyKeys } from "./check";

export type ConnState = "idle" | "connecting" | "missing" | "offline" | "locked" | "unpaired" | "pairing" | "ready";

export const USERNAME_MAX = 1024;
export const PASSWORD_MAX = 4096;
export const EMAIL_MAX = 254;

export type MenuKind = "login" | "new" | "otp";
export type FillPart = "all" | "username" | "password";
export type FormKind = "login" | "signup" | "change";
export type BarChoice = "save" | "dismiss" | "undo";

/** What a frame found, sent when it changes. */
export interface FrameReport {
  t: "frame";
  /** Any login, signup, change or code field. */
  fields: boolean;
  /** A visible field that a fill on page load could use. */
  visible: boolean;
  /** Forms with a visible password field. After a submit, the same form again means it failed. */
  forms: FormKind[];
}

export type ContentMessage =
  | FrameReport
  | { t: "focus" }
  /** `click`: the person asked for it, which also counts as wanting the app after it quit. */
  | { t: "menu"; kind: MenuKind; click: boolean }
  /** `dpr` is the frame's devicePixelRatio, compared with the top frame's to catch a frame zoomed by its parent. */
  | { t: "fill"; id: string; part: FillPart; dpr: number }
  | { t: "otp"; id: string; dpr: number }
  /** A password for this frame's site, within the limits its field declares. */
  | { t: "generate"; length: number; symbols: boolean }
  /** `sure`: a real submit, not a click on something that may not be one. */
  | { t: "captured"; kind: FormKind; username: string; password: string; sure: boolean }
  /** The first step of a two-step login or signup, before the password. */
  | { t: "username"; username: string }
  | { t: "success" }
  /** The form came back or showed an error after the submit. */
  | { t: "failed" }
  | { t: "bar"; choice: BarChoice }
  /** A signup form is on screen in the top frame: may the default email be offered? */
  | { t: "signup" }
  /** The default email bar was closed: not again on this site until the browser restarts. */
  | { t: "signup-close" }
  /** Addresses for an empty email field. `login`: only when nothing is saved for the page. */
  | { t: "emails"; login: boolean }
  /** An address typed on the step before, on this site. */
  | { t: "flow" }
  | { t: "open" };

export interface MenuItem {
  id: string;
  title: string;
  username: string;
  otp: boolean;
}

export interface MenuReply {
  state: ConnState;
  host: string;
  items: MenuItem[];
}

export interface Address {
  address: string;
  default: boolean;
}

export interface FillReply {
  username?: string;
  password?: string;
  error?: string;
}

/** What the shortcut found in a frame. */
export interface CommandReply {
  form: "login" | "signup" | "otp" | "none";
  /** A signup form sure enough to offer by itself. */
  sure: boolean;
  /** An address is already typed in it. */
  typed: boolean;
  length: number;
  symbols: boolean;
}

/** Service worker to a content script. */
export type WorkerMessage =
  | { t: "fill"; auto: boolean; mode: MenuKind | "signup"; username?: string; password?: string; code?: string }
  /** `ms`: how long "Saved" stays. */
  | { t: "bar"; action: "save" | "update" | "saved"; host: string; username: string; title: string; ms?: number }
  | { t: "bar-close" }
  | { t: "state"; state: ConnState }
  /** Asks the top frame for its devicePixelRatio. */
  | { t: "zoom" }
  /** The shortcut was pressed: what is here? */
  | { t: "command" }
  /** The shortcut on a login form without exactly one exact login. */
  | { t: "open-menu" };

const KINDS: readonly MenuKind[] = ["login", "new", "otp"];
const FILL_MODES: readonly string[] = [...KINDS, "signup"];
const PARTS: readonly FillPart[] = ["all", "username", "password"];
const FORMS: readonly FormKind[] = ["login", "signup", "change"];

export const GEN_MIN = 8;
export const GEN_MAX = 128;

export const isRatio = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v > 0 && v < 100;

const isForms = (v: unknown): v is FormKind[] =>
  Array.isArray(v) && v.length <= FORMS.length && v.every((x) => FORMS.includes(x as FormKind)) && new Set(v).size === v.length;

export function parseContentMessage(m: unknown): ContentMessage | null {
  if (!isObj(m) || typeof m.t !== "string") return null;
  switch (m.t) {
    case "frame":
      if (!onlyKeys(m, ["t", "fields", "visible", "forms"]) || !isBool(m.fields) || !isBool(m.visible) || !isForms(m.forms)) return null;
      return { t: "frame", fields: m.fields, visible: m.visible, forms: [...m.forms] };
    case "focus":
    case "success":
    case "failed":
    case "signup":
    case "signup-close":
    case "flow":
    case "open":
      return onlyKeys(m, ["t"]) ? { t: m.t } : null;
    case "menu":
      return onlyKeys(m, ["t", "kind", "click"]) && KINDS.includes(m.kind as MenuKind) && isBool(m.click)
        ? { t: "menu", kind: m.kind as MenuKind, click: m.click }
        : null;
    case "fill":
      return onlyKeys(m, ["t", "id", "part", "dpr"]) && isId(m.id) && PARTS.includes(m.part as FillPart) && isRatio(m.dpr)
        ? { t: "fill", id: m.id, part: m.part as FillPart, dpr: m.dpr }
        : null;
    case "otp":
      return onlyKeys(m, ["t", "id", "dpr"]) && isId(m.id) && isRatio(m.dpr) ? { t: "otp", id: m.id, dpr: m.dpr } : null;
    case "generate":
      return onlyKeys(m, ["t", "length", "symbols"]) && isInt(m.length, GEN_MIN, GEN_MAX) && isBool(m.symbols)
        ? { t: "generate", length: m.length, symbols: m.symbols }
        : null;
    case "captured":
      if (!onlyKeys(m, ["t", "kind", "username", "password", "sure"]) || !isBool(m.sure)) return null;
      if (!FORMS.includes(m.kind as FormKind) || !isStr(m.username, USERNAME_MAX) || !isStr(m.password, PASSWORD_MAX, 1)) return null;
      return { t: "captured", kind: m.kind as FormKind, username: m.username, password: m.password, sure: m.sure };
    case "username":
      return onlyKeys(m, ["t", "username"]) && isStr(m.username, USERNAME_MAX, 1) ? { t: "username", username: m.username } : null;
    case "bar":
      return onlyKeys(m, ["t", "choice"]) && (m.choice === "save" || m.choice === "dismiss" || m.choice === "undo") ? { t: "bar", choice: m.choice } : null;
    case "emails":
      return onlyKeys(m, ["t", "login"]) && isBool(m.login) ? { t: "emails", login: m.login } : null;
    default:
      return null;
  }
}

export function parseWorkerMessage(m: unknown): WorkerMessage | null {
  if (!isObj(m) || typeof m.t !== "string") return null;
  switch (m.t) {
    case "fill": {
      if (!isBool(m.auto) || !FILL_MODES.includes(m.mode as string)) return null;
      if (m.username !== undefined && !isStr(m.username, USERNAME_MAX)) return null;
      if (m.password !== undefined && !isStr(m.password, PASSWORD_MAX)) return null;
      if (m.code !== undefined && !isStr(m.code, 16, 4)) return null;
      return { t: "fill", auto: m.auto, mode: m.mode, username: m.username, password: m.password, code: m.code } as WorkerMessage;
    }
    case "bar": {
      if (m.action !== "save" && m.action !== "update" && m.action !== "saved") return null;
      if (!isStr(m.host, 253) || !isStr(m.username, USERNAME_MAX) || !isStr(m.title, 1024)) return null;
      if (m.ms !== undefined && !isInt(m.ms, 0, 60_000)) return null;
      const bar: WorkerMessage = { t: "bar", action: m.action, host: m.host, username: m.username, title: m.title };
      if (typeof m.ms === "number") bar.ms = m.ms;
      return bar;
    }
    case "bar-close":
    case "zoom":
    case "command":
    case "open-menu":
      return { t: m.t };
    case "state":
      return isStr(m.state, 16) ? { t: "state", state: m.state as ConnState } : null;
    default:
      return null;
  }
}

export function parseCommandReply(r: unknown): CommandReply | null {
  if (!isObj(r) || !["login", "signup", "otp", "none"].includes(r.form as string)) return null;
  if (!isBool(r.sure) || !isBool(r.typed) || !isInt(r.length, GEN_MIN, GEN_MAX) || !isBool(r.symbols)) return null;
  return { form: r.form as CommandReply["form"], sure: r.sure, typed: r.typed, length: r.length, symbols: r.symbols };
}

/** Popup to service worker, over a port named "popup". */
export type PopupRequest =
  | { t: "site"; tabId: number }
  | { t: "fill"; tabId: number; id: string }
  | { t: "fill-new"; tabId: number; password: string }
  | { t: "copy"; id: string; field: "username" | "password" | "otp" }
  | { t: "search"; q: string }
  | { t: "generate"; length: number; symbols: boolean }
  | { t: "pair" }
  | { t: "cancel-pair" }
  | { t: "unlock" }
  | { t: "lock" }
  | { t: "open"; id?: string }
  | { t: "retry" };

export interface PopupStatus {
  state: ConnState;
  code: string | null;
  denied: boolean;
}

export interface SiteReply {
  /** Host of the page, "" when the tab has no page we can fill. */
  host: string;
  /** The page has fields to fill. */
  fields: boolean;
  items: Array<MenuItem & { exact: boolean }>;
}

export type PopupPush = { t: "status"; status: PopupStatus } | { t: "items" };

export function parsePopupRequest(m: unknown): (PopupRequest & { i: number }) | null {
  if (!isObj(m) || !isInt(m.i, 1, Number.MAX_SAFE_INTEGER) || typeof m.t !== "string") return null;
  const i = m.i;
  const tab = isInt(m.tabId, 0, 2 ** 31);
  switch (m.t) {
    case "site":
      return tab ? { i, t: "site", tabId: m.tabId as number } : null;
    case "fill":
      return tab && isId(m.id) ? { i, t: "fill", tabId: m.tabId as number, id: m.id } : null;
    case "fill-new":
      return tab && isStr(m.password, 1024, 1) ? { i, t: "fill-new", tabId: m.tabId as number, password: m.password } : null;
    case "copy":
      return isId(m.id) && (m.field === "username" || m.field === "password" || m.field === "otp") ? { i, t: "copy", id: m.id, field: m.field } : null;
    case "search":
      return isStr(m.q, 200) ? { i, t: "search", q: m.q } : null;
    case "generate":
      return isInt(m.length, 8, 128) && isBool(m.symbols) ? { i, t: "generate", length: m.length, symbols: m.symbols } : null;
    case "open":
      if (m.id !== undefined && !isId(m.id)) return null;
      return m.id === undefined ? { i, t: "open" } : { i, t: "open", id: m.id as string };
    case "pair":
    case "cancel-pair":
    case "unlock":
    case "lock":
    case "retry":
      return { i, t: m.t };
    default:
      return null;
  }
}
